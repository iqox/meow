use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Duration;

use meow_config::MAX_COPIES;
use meow_player::{
    DataAnswer, DataError, DataRequest, MAX_OTHER_WORLDS, MAX_WAITING_DATA_REQUESTS,
    answer_requests,
};
use meow_plugins::{PluginConfigs, UnsavedConfig};
use meow_storage::{SavedData, plugin_folder, private_file};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until, timeout};

pub(crate) const PLUGIN_DATA_FOLDER: &str = "plugin_data";
const OLD_DATA_PATH: &str = "data.redb";
const SAVE_PAUSE: Duration = Duration::from_secs(1);
const PAUSE_PER_SAVE_TIME: u32 = 20;
const BATCH: usize = 256;
const ASKERS: usize = 1 + MAX_OTHER_WORLDS + MAX_COPIES as usize;
const CLOSING_GRACE: Duration = Duration::from_secs(5);

pub enum LedgerOrder {
    Answer {
        id: u64,
        request: DataRequest,
        answers: mpsc::Sender<(u64, DataAnswer)>,
    },
    Save(oneshot::Sender<Result<(), io::Error>>),
}

pub(crate) fn ask_ledger(
    ledger: &mpsc::Sender<LedgerOrder>,
    id: u64,
    request: DataRequest,
    answers: &mpsc::Sender<(u64, DataAnswer)>,
) -> Result<(), DataError> {
    let order = LedgerOrder::Answer {
        id,
        request,
        answers: answers.clone(),
    };
    ledger.try_send(order).map_err(|err| match err {
        TrySendError::Full(_) => DataError::Busy,
        TrySendError::Closed(_) => DataError::NotSaved,
    })
}

pub(crate) fn open_data() -> Result<SavedData, io::Error> {
    let (folder, old) = (Path::new(PLUGIN_DATA_FOLDER), Path::new(OLD_DATA_PATH));
    let mut data = SavedData::open(folder).map_err(io::Error::other)?;
    if !old.try_exists()? {
        return Ok(data);
    }
    let unreadable = data
        .import(old)
        .map_err(|err| io::Error::other(format!("{OLD_DATA_PATH} was not converted: {err}")))?;
    if unreadable > 0 {
        tracing::warn!(unreadable, "values of {OLD_DATA_PATH} that cannot be read");
    }
    let kept = format!("{OLD_DATA_PATH}.old");
    std::fs::rename(old, &kept)?;
    tracing::info!(
        kept,
        new = PLUGIN_DATA_FOLDER,
        "the data of the plugins has new files"
    );
    Ok(data)
}

pub struct LedgerThread {
    orders: mpsc::Sender<LedgerOrder>,
    ended: oneshot::Receiver<()>,
}

impl LedgerThread {
    pub fn start(data: SavedData, configs: PluginConfigs) -> Result<Self, io::Error> {
        let (orders, received) = mpsc::channel(ASKERS * MAX_WAITING_DATA_REQUESTS);
        let (end, ended) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?;
        std::thread::Builder::new()
            .name("ledger".to_owned())
            .spawn(move || {
                runtime.block_on(keep(Keeper { data, configs }, received));
                let _ = end.send(());
            })?;
        Ok(Self { orders, ended })
    }

    #[must_use]
    pub fn orders(&self) -> mpsc::Sender<LedgerOrder> {
        self.orders.clone()
    }

    pub async fn close(self) {
        drop(self.orders);
        if !matches!(timeout(CLOSING_GRACE, self.ended).await, Ok(Ok(()))) {
            tracing::error!("closing before the data of the plugins was saved");
        }
    }
}

struct Keeper {
    data: SavedData,
    configs: PluginConfigs,
}

impl Keeper {
    fn has_changes(&self) -> bool {
        self.data.has_changes() || self.configs.has_unsaved()
    }

    fn save(&mut self) -> Result<(), io::Error> {
        let mut result = self.data.save().map_err(io::Error::other);
        for config in self.configs.unsaved() {
            let written = write_config(self.data.folder(), &config);
            if written.is_ok() {
                self.configs.mark_saved(&config);
            }
            result = result.and(written);
        }
        result
    }
}

fn write_config(folder: &Path, config: &UnsavedConfig) -> Result<(), io::Error> {
    let folder = folder.join(plugin_folder(&config.file.plugin));
    let path = folder.join(&config.file.name);
    let wrong =
        |err: &dyn std::fmt::Display| io::Error::other(format!("{}: {err}", path.display()));
    let text = config.text().map_err(|err| wrong(&err))?;
    std::fs::create_dir_all(&folder).map_err(|err| wrong(&err))?;
    private_file::write(&path, text.as_bytes()).map_err(|err| wrong(&err))
}

async fn keep(mut keeper: Keeper, mut orders: mpsc::Receiver<LedgerOrder>) {
    let mut changes = keeper.configs.changes();
    let mut batch = Vec::with_capacity(BATCH);
    let mut next_save = None;
    let mut pause = SAVE_PAUSE;
    let mut is_failing = false;
    loop {
        if next_save.is_none() && keeper.has_changes() {
            next_save = Some(Instant::now() + pause);
        }
        let received = tokio::select! {
            received = orders.recv_many(&mut batch, BATCH) => Some(received),
            () = changes.wait() => None,
            () = sleep_until(next_save.unwrap_or_else(Instant::now)), if next_save.is_some() => None,
        };
        serve(&mut keeper, batch.drain(..));
        let is_closing = received == Some(0);
        if is_closing || next_save.is_some_and(|moment| moment <= Instant::now()) {
            let began = Instant::now();
            is_failing = save(&mut keeper, is_failing);
            pause = SAVE_PAUSE.max(began.elapsed() * PAUSE_PER_SAVE_TIME);
            next_save = None;
        }
        if is_closing {
            return;
        }
    }
}

fn save(keeper: &mut Keeper, was_failing: bool) -> bool {
    match keeper.save() {
        Ok(()) if was_failing => tracing::info!("the data of the plugins is saved again"),
        Ok(()) => {}
        Err(err) => {
            if !was_failing {
                tracing::error!(%err, "the data of the plugins was not saved, trying again soon");
            }
            return true;
        }
    }
    false
}

fn serve(keeper: &mut Keeper, orders: impl Iterator<Item = LedgerOrder>) {
    let mut askers = Vec::new();
    let mut requests = Vec::new();
    let mut savers = Vec::new();
    for order in orders {
        match order {
            LedgerOrder::Answer {
                id,
                request,
                answers,
            } => {
                askers.push((id, answers));
                requests.push(request);
            }
            LedgerOrder::Save(saver) => savers.push(saver),
        }
    }
    let work = AssertUnwindSafe(|| answer_requests(&mut keeper.data, requests));
    let answers = if let Ok((answers, errors)) = catch_unwind(work) {
        for err in errors {
            tracing::error!(%err, "the data of the plugins could not be read");
        }
        answers
    } else {
        tracing::error!("the ledger failed");
        vec![Err(DataError::NotSaved); askers.len()]
    };
    for ((id, asker), answer) in askers.into_iter().zip(answers) {
        let _ = asker.try_send((id, answer));
    }
    for saver in savers {
        let _ = saver.send(keeper.save());
    }
}
