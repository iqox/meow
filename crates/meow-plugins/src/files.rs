use std::ops::ControlFlow;

use meow_contract::{ConfigValue, Order, Question, Reply};

use crate::configs::ConfigFileError;
use crate::plugin::Loaded;

pub(crate) fn obey(code: &Loaded, order: Order) -> Option<Order> {
    let plugin = &code.compiled.name;
    match order {
        Order::StartConfig(file, source) => code.configs.start(plugin, &file, &source),
        Order::ChangeConfig(place, nodes) if nodes.is_empty() => {
            code.configs.change(plugin, &place, None);
        }
        Order::ChangeConfig(place, nodes) => match ConfigValue::from_nodes(nodes) {
            Some(value) => code.configs.change(plugin, &place, Some(value)),
            None => {
                let err = ConfigFileError::InvalidValue;
                code.configs.warn(plugin, &place.file, &err);
            }
        },
        other => return Some(other),
    }
    None
}

pub(crate) fn answer(code: &Loaded, question: Question) -> ControlFlow<Reply, Question> {
    let plugin = &code.compiled.name;
    ControlFlow::Break(match question {
        Question::Options => {
            let values = code.option_values.clone();
            values.map_or(Reply::Nothing, Reply::Options)
        }
        Question::HasConfig(place) => {
            Reply::Bool(code.configs.look(plugin, &place, |_| ()).is_some())
        }
        Question::ConfigNames(place) => Reply::Names(code.configs.names(plugin, &place)),
        Question::ReadConfig(place) => {
            let value = code.configs.look(plugin, &place, ConfigValue::clone);
            let reply = value.map_or(Reply::Nothing, |value| Reply::Config(value.into_nodes()));
            if meow_contract::write(&reply).is_none() {
                let err = ConfigFileError::TooLargeToRead;
                code.configs.warn(plugin, &place.file, &err);
                return ControlFlow::Break(Reply::Nothing);
            }
            reply
        }
        other => return ControlFlow::Continue(other),
    })
}
