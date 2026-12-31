use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use crate::setup::SetupError;

pub const MAX_OPTIONS_NAME_BYTES: usize = 64;

type Shared = Arc<dyn Any + Send + Sync>;

type Source = Box<dyn Fn() -> Result<Shared, SetupError> + Send + Sync>;

#[derive(Default)]
pub struct OptionPlans(Vec<(TypeId, Source)>);

impl OptionPlans {
    pub(crate) fn add_source<T: Send + Sync + 'static>(
        &mut self,
        read: impl Fn() -> Result<T, SetupError> + Send + Sync + 'static,
    ) -> Result<(), SetupError> {
        let kind = TypeId::of::<T>();
        if self.0.iter().any(|(used, _)| *used == kind) {
            return Err("the type of these options is already in use".into());
        }
        let read = move || Ok(Arc::new(read()?) as Shared);
        self.0.push((kind, Box::new(read)));
        Ok(())
    }

    pub fn read(&self) -> Result<ModuleOptions, SetupError> {
        let mut options = BTreeMap::new();
        for (kind, read) in &self.0 {
            options.insert(*kind, read()?);
        }
        Ok(ModuleOptions(Arc::new(options)))
    }
}

#[derive(Clone, Default)]
pub struct ModuleOptions(Arc<BTreeMap<TypeId, Shared>>);

impl ModuleOptions {
    pub(crate) fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        let shared = self.0.get(&TypeId::of::<T>())?;
        Arc::clone(shared).downcast().ok()
    }
}

impl fmt::Debug for ModuleOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ModuleOptions")
            .field("count", &self.0.len())
            .finish()
    }
}
