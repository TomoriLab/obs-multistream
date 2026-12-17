#![allow(clippy::expect_used)]

use obs_multistream_destinations::{Encoder, wire::HardwareDevice};
use obs_multistream_plugin::application::devices::{Inventory, NativeDevice, Selector};

fn item(encoder: Encoder, value: char, selector: &str) -> NativeDevice {
    let prefix = if encoder == Encoder::Nvenc {
        "nv-"
    } else {
        "va-"
    };
    NativeDevice::checked(
        HardwareDevice {
            encoder,
            id: format!("{prefix}{}", value.to_string().repeat(64)),
            name: "Graphics device".to_string(),
        },
        selector,
    )
    .expect("valid hardware descriptor")
}

#[test]
fn moving_an_adapter_to_a_new_index_keeps_its_identity() {
    let mut inventory = Inventory::default();
    let a = item(Encoder::Nvenc, 'a', "1");
    let id = a.public.id.clone();
    inventory
        .replace(Encoder::Nvenc, vec![item(Encoder::Nvenc, 'b', "0"), a])
        .expect("adapters");
    assert_eq!(
        inventory.select(Encoder::Nvenc, &id),
        Some(&Selector::Nvenc(1))
    );
    inventory
        .replace(
            Encoder::Nvenc,
            vec![
                item(Encoder::Nvenc, 'a', "0"),
                item(Encoder::Nvenc, 'b', "1"),
            ],
        )
        .expect("swapped");
    assert_eq!(
        inventory.select(Encoder::Nvenc, &id),
        Some(&Selector::Nvenc(0))
    );
    assert!(inventory.select(Encoder::Vaapi, &id).is_none());
    assert!(inventory.select(Encoder::Nvenc, "0").is_none());
    inventory
        .replace(Encoder::Nvenc, vec![item(Encoder::Nvenc, 'b', "0")])
        .expect("removed");
    assert_eq!(inventory.select(Encoder::Nvenc, &id), None);
}

#[test]
fn invalid_or_conflicting_selectors_clear_only_the_affected_backend() {
    let mut inventory = Inventory::default();
    inventory
        .replace(
            Encoder::Vaapi,
            vec![item(Encoder::Vaapi, 'e', "/dev/dri/renderD128")],
        )
        .expect("VAAPI");
    let card = item(Encoder::Nvenc, 'a', "0");
    let public = card.public.clone();
    for invalid in ["", "-1", "00", "/dev/dri/renderD129", "256", "NaN"] {
        assert!(NativeDevice::checked(public.clone(), invalid).is_none());
    }
    inventory
        .replace(Encoder::Nvenc, vec![card])
        .expect("first");
    assert!(
        inventory
            .replace(
                Encoder::Nvenc,
                vec![
                    item(Encoder::Nvenc, 'b', "1"),
                    item(Encoder::Nvenc, 'a', "1")
                ]
            )
            .is_err()
    );
    assert_eq!(inventory.public().len(), 1);
    assert!(inventory.select(Encoder::Nvenc, &public.id).is_none());
    assert!(
        inventory
            .replace(
                Encoder::Nvenc,
                vec![
                    item(Encoder::Nvenc, 'b', "0"),
                    item(Encoder::Nvenc, 'b', "1")
                ]
            )
            .is_err()
    );
    assert!(
        inventory
            .replace(Encoder::Vaapi, vec![item(Encoder::Nvenc, 'a', "1")])
            .is_err()
    );
    assert!(inventory.public().is_empty());
}

#[test]
fn native_render_node_never_comes_from_the_saved_profile_or_wire() {
    let va = item(Encoder::Vaapi, 'f', "/dev/dri/renderD133");
    for path in [
        "/tmp/card0",
        "/dev/dri/card0",
        "/dev/dri/renderD000",
        "/dev/dri/renderD128/tool",
        "/dev/dri/renderD-1",
    ] {
        assert!(NativeDevice::checked(va.public.clone(), path).is_none());
    }
    let id = va.public.id.clone();
    let mut inventory = Inventory::default();
    inventory
        .replace(Encoder::Vaapi, vec![va])
        .expect("VAAPI adapter");
    assert_eq!(
        inventory.select(Encoder::Vaapi, &id),
        Some(&Selector::Vaapi("/dev/dri/renderD133".into()))
    );
    assert!(!format!("{:?}", inventory.public()).contains("renderD"));
}
