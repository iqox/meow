use meow_contract::{SceneData, SceneStep, ViewAim, ViewData};
use meow_player::{
    CameraView, Control, Easing, Fade, LONGEST_SCENE_STEP_TICKS, MAX_SCENE_STEPS, MAX_TRAVEL_VIEWS,
    PlayerId, Scene,
};

use crate::check::{Ledger, is_valid_world_pos};
use crate::players::{MAX_FADE_TICKS, MAX_SHAKE_INTENSITY, shake_kind};
use crate::shelf::Shelf;

const MAX_FOLLOW_OFFSET: f32 = 30_000_000.0;
const NARROWEST_ZOOM: f32 = 30.0;
const WIDEST_ZOOM: f32 = 110.0;

pub(crate) fn play_scene(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    id: PlayerId,
    data: SceneData,
) {
    let Some(scene) = build_scene(data) else {
        return;
    };
    if let Some(mut player) = level.player(id)
        && player.play_scene(scene)
        && let Some(number) = player.scene()
    {
        ledger.traces.scenes.insert(id, number);
    }
}

pub(crate) fn release_camera(level: &mut Control<'_, Shelf>, ledger: &mut Ledger, id: PlayerId) {
    if let Some(mut player) = level.player(id)
        && let Some(number) = player.scene()
        && ledger.traces.scenes.get(&id) == Some(&number)
    {
        ledger.traces.scenes.remove(&id);
        player.release_camera();
    }
}

fn build_scene(data: SceneData) -> Option<Scene> {
    if data.steps.is_empty() || data.steps.len() > MAX_SCENE_STEPS {
        return None;
    }
    let mut scene = Scene::new();
    if !data.is_locked {
        scene = scene.unlocked();
    }
    for step in data.steps {
        scene = match step {
            SceneStep::Cut(view) => scene.cut(build_view(view)?),
            SceneStep::Glide(view, ticks) => {
                if u64::from(ticks) > LONGEST_SCENE_STEP_TICKS {
                    return None;
                }
                scene.glide(build_view(view)?, u64::from(ticks), Easing::InOutSine)
            }
            SceneStep::Travel(views, ticks) => {
                if !(2..=MAX_TRAVEL_VIEWS).contains(&views.len())
                    || u64::from(ticks) > LONGEST_SCENE_STEP_TICKS
                {
                    return None;
                }
                let mut built = Vec::with_capacity(views.len());
                for view in views {
                    built.push(build_view(view)?);
                }
                scene.travel(built, u64::from(ticks))
            }
            SceneStep::Follow(target, offset) => {
                if !offset
                    .iter()
                    .all(|axis| axis.is_finite() && axis.abs() <= MAX_FOLLOW_OFFSET)
                {
                    return None;
                }
                scene.follow(target, offset)
            }
            SceneStep::Watch(target) => scene.watch(target),
            SceneStep::Wait(ticks) => {
                if u64::from(ticks) > LONGEST_SCENE_STEP_TICKS {
                    return None;
                }
                scene.wait(u64::from(ticks))
            }
            SceneStep::Fade(fade) => {
                if !fade.times.iter().all(|ticks| *ticks <= MAX_FADE_TICKS) {
                    return None;
                }
                let [darken, stay, clear] = fade.times.map(u64::from);
                scene.fade(Fade::to(fade.colour).times(darken, stay, clear))
            }
            SceneStep::Stay => scene.stay(),
            SceneStep::Zoom(degrees, ticks) => {
                if !degrees.is_finite()
                    || !(NARROWEST_ZOOM..=WIDEST_ZOOM).contains(&degrees)
                    || u64::from(ticks) > LONGEST_SCENE_STEP_TICKS
                {
                    return None;
                }
                scene.zoom(degrees, u64::from(ticks), Easing::InOutSine)
            }
            SceneStep::Shake(kind, strength, ticks) => {
                if !strength.is_finite()
                    || strength <= 0.0
                    || strength > MAX_SHAKE_INTENSITY
                    || ticks == 0
                    || u64::from(ticks) > LONGEST_SCENE_STEP_TICKS
                {
                    return None;
                }
                scene.shake(shake_kind(kind), strength, u64::from(ticks))
            }
        };
    }
    Some(scene)
}

fn build_view(view: ViewData) -> Option<CameraView> {
    if !is_valid_world_pos(view.position) {
        return None;
    }
    let camera = CameraView::at(view.position);
    match view.aim {
        ViewAim::Turned { pitch, yaw } => {
            if !pitch.is_finite() || !(-90.0..=90.0).contains(&pitch) || !yaw.is_finite() {
                return None;
            }
            Some(camera.turned(pitch, yaw))
        }
        ViewAim::LookingAt(target) => {
            if !is_valid_world_pos(target) {
                return None;
            }
            Some(camera.looking_at(target))
        }
    }
}
