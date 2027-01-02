use meow_contract::{Event, Order, read, write};

#[test]
fn plugins_that_are_already_published_understand_the_same_bytes() {
    let events = [
        (Event::Start, vec![0]),
        (Event::Join { player: 5 }, vec![1, 5]),
        (
            Event::Hurt {
                player: 5,
                attacker: Some(6),
                amount: 1.0,
            },
            vec![8, 5, 1, 6, 0, 0, 128, 63],
        ),
        (
            Event::Death {
                player: 5,
                killer: None,
            },
            vec![10, 5, 0],
        ),
        (
            Event::WasHurt {
                player: 5,
                attacker: None,
                amount: 1.0,
            },
            vec![20, 5, 0, 0, 0, 128, 63],
        ),
        (
            Event::Dying {
                player: 5,
                killer: Some(6),
            },
            vec![21, 5, 1, 6],
        ),
    ];
    for (event, bytes) in events {
        assert_eq!(write(&event), Some(bytes), "{event:?}");
    }
}

#[test]
fn a_plugin_ignores_what_a_newer_server_adds_at_the_end() {
    assert_eq!(read(&[1, 5, 9, 9]), Some(Event::Join { player: 5 }));
    assert_eq!(read::<Event>(&[1]), None);
}

#[test]
fn a_skin_keeps_its_bytes_when_it_is_copied_at_once() {
    let order = Order::SetSkin(5, vec![7, 200, 0], true);
    let bytes = write(&order).unwrap();
    assert!(bytes.ends_with(&[5, 3, 7, 200, 0, 1]), "{bytes:?}");
    assert_eq!(read(&bytes), Some(order));
}
