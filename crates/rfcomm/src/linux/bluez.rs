//! The paired devices, read from BlueZ over the system's message bus.

use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use zbus::connection::Builder;
use zbus::names::OwnedInterfaceName;
use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant};

use crate::{Error, PairedDevice, parse_address};

/// How long BlueZ may take to list its objects. It answers from memory, and the caller
/// can be the thread that draws the user interface.
const ANSWER_LIMIT: Duration = Duration::from_secs(1);

type Address = [u8; 6];
type Properties = HashMap<String, OwnedVariant>;
type Objects = HashMap<OwnedObjectPath, HashMap<OwnedInterfaceName, Properties>>;

/// Lists the devices paired with any adapter. It reads what BlueZ has stored and sends
/// nothing over the air.
pub(super) fn paired_devices() -> Result<Vec<PairedDevice>, Error> {
    let objects = objects()?;
    if adapters(&objects).is_empty() {
        return Err(Error::Unavailable);
    }
    Ok(paired(&objects)
        .into_iter()
        .map(|(address, device)| PairedDevice {
            address: hyphenated(address),
            name: device.name.unwrap_or_default(),
            class_of_device: device.class,
        })
        .collect())
}

/// The address of the adapter the device is paired with. Without it the kernel connects
/// from the first adapter that is on, which need not be the one that has the pairing.
pub(super) fn adapter_for(device: Address) -> Option<Address> {
    paired(&objects().ok()?).remove(&device)?.adapter
}

/// Asks BlueZ for everything it knows.
fn objects() -> Result<Objects, Error> {
    let (send, answer) = mpsc::channel();
    // `ask` limits only the time its calls take. A thread of its own lets the caller go
    // on when the connection to the bus takes longer.
    thread::Builder::new()
        .name("bluetooth-devices".into())
        .spawn(move || {
            let _ = send.send(zbus::block_on(ask()));
        })
        .map_err(|_| Error::Unavailable)?;
    match answer.recv_timeout(ANSWER_LIMIT) {
        Ok(Ok(Some(objects))) => Ok(objects),
        // The bus or BlueZ is missing, refuses the call or does not answer.
        _ => Err(Error::Unavailable),
    }
}

/// `None` when BlueZ is not running.
async fn ask() -> zbus::Result<Option<Objects>> {
    let bus = Builder::system()
        .method_timeout(ANSWER_LIMIT)
        .build()
        .await?;
    // A call to an absent BlueZ makes the bus start it. On a computer without Bluetooth
    // that ends only when the bus gives up, which takes far longer than the limit.
    let running = bus
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &"org.bluez",
        )
        .await?
        .body()
        .deserialize::<bool>()?;
    if !running {
        return Ok(None);
    }
    bus.call_method(
        Some("org.bluez"),
        "/",
        Some("org.freedesktop.DBus.ObjectManager"),
        "GetManagedObjects",
        &(),
    )
    .await?
    .body()
    .deserialize()
    .map(Some)
}

/// The properties of every object that has the interface, by the object's path.
fn having<'a>(
    objects: &'a Objects,
    interface: &'a str,
) -> impl Iterator<Item = (&'a str, &'a Properties)> {
    objects.iter().filter_map(move |(path, interfaces)| {
        let (_, properties) = interfaces
            .iter()
            .find(|(name, _)| name.as_str() == interface)?;
        Some((path.as_str(), properties))
    })
}

fn text<'a>(properties: &'a Properties, name: &str) -> Option<&'a str> {
    properties.get(name)?.try_into().ok()
}

fn flag(properties: &Properties, name: &str) -> bool {
    properties
        .get(name)
        .is_some_and(|value| bool::try_from(value) == Ok(true))
}

fn address(properties: &Properties) -> Option<Address> {
    parse_address(text(properties, "Address")?).ok()
}

/// `None` when the class is zero or its major class is 0x1f, for no category.
fn class_of_device(properties: &Properties) -> Option<u32> {
    let class = u32::try_from(properties.get("Class")?).ok()?;
    let major = (class >> 8) & 0x1f;
    (class != 0 && major != 0x1f).then_some(class)
}

struct Adapter {
    address: Address,
    on: bool,
}

/// The adapters by their paths.
fn adapters(objects: &Objects) -> HashMap<&str, Adapter> {
    having(objects, "org.bluez.Adapter1")
        .filter_map(|(path, properties)| {
            let address = address(properties)?;
            let on = flag(properties, "Powered");
            Some((path, Adapter { address, on }))
        })
        .collect()
}

#[derive(Debug, Default, PartialEq)]
struct Device {
    name: Option<String>,
    class: Option<u32>,
    adapter: Option<Address>,
}

/// Whether the device has a pairing that Bluetooth Classic can use. The Classic
/// bearer says so where BlueZ offers its `Paired` property. Versions before 5.88 can
/// offer the interface without the property. `Device1` alone does not tell the kind of
/// pairing, so a paired device counts unless its address is random.
fn is_paired(objects: &Objects, path: &str, device: &Properties) -> bool {
    let bearer = having(objects, "org.bluez.Bearer.BREDR1")
        .find(|(bearer, properties)| *bearer == path && properties.contains_key("Paired"));
    match bearer {
        Some((_, bearer)) => flag(bearer, "Paired"),
        // Only Bluetooth LE has random addresses.
        None => flag(device, "Paired") && text(device, "AddressType") != Some("random"),
    }
}

/// The devices paired for Bluetooth Classic, as far as BlueZ tells.
///
/// BlueZ has an object for each adapter a device is paired with, and can have two on one
/// adapter for a device that also speaks Bluetooth LE. Such objects need not have the
/// same properties, so what they say is put together by address.
fn paired(objects: &Objects) -> BTreeMap<Address, Device> {
    let adapters = adapters(objects);
    let mut found: Vec<_> = having(objects, "org.bluez.Device1")
        .map(|(path, properties)| {
            let adapter = properties
                .get("Adapter")
                .and_then(|value| <&ObjectPath<'_>>::try_from(value).ok())
                .and_then(|path| adapters.get(path.as_str()));
            (path, adapter, properties)
        })
        .collect();
    // The object of an adapter that is on decides first. The path settles the rest, so
    // the same objects always give the same devices.
    found.sort_by_key(|(path, adapter, _)| (!adapter.is_some_and(|adapter| adapter.on), *path));
    let mut devices = BTreeMap::<Address, Device>::new();
    for (path, adapter, properties) in found {
        if !is_paired(objects, path, properties) {
            continue;
        }
        let Some(address) = address(properties) else {
            continue;
        };
        let device = devices.entry(address).or_default();
        device.name = device.name.take().or_else(|| {
            // BlueZ gives the address as the alias of a device whose name it lacks.
            text(properties, "Alias")
                .filter(|alias| *alias != hyphenated(address))
                .map(str::to_owned)
        });
        device.class = device.class.or_else(|| class_of_device(properties));
        device.adapter = device.adapter.or(adapter.map(|adapter| adapter.address));
    }
    devices
}

fn hyphenated([a, b, c, d, e, f]: Address) -> String {
    format!("{a:02X}-{b:02X}-{c:02X}-{d:02X}-{e:02X}-{f:02X}")
}

#[cfg(test)]
mod tests {
    use zbus::Str;

    use super::*;

    const HEADSET: Address = [2, 0, 0, 0, 0, 0x1a];
    const HEADSET_CLASS: u32 = 0x24_0404;

    fn string(value: &str) -> OwnedVariant {
        Str::from(value).into()
    }

    fn object(
        path: &str,
        interface: &str,
        properties: &[(&str, OwnedVariant)],
    ) -> (
        OwnedObjectPath,
        HashMap<OwnedInterfaceName, HashMap<String, OwnedVariant>>,
    ) {
        let properties = properties
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        (
            path.try_into().unwrap(),
            HashMap::from([(interface.try_into().unwrap(), properties)]),
        )
    }

    fn adapter(
        path: &str,
        address: &str,
        on: bool,
    ) -> (OwnedObjectPath, HashMap<OwnedInterfaceName, Properties>) {
        object(
            path,
            "org.bluez.Adapter1",
            &[("Address", string(address)), ("Powered", on.into())],
        )
    }

    /// A paired device. The changes add to its properties or replace them.
    fn device(
        adapter: &str,
        id: &str,
        changes: &[(&str, OwnedVariant)],
    ) -> (OwnedObjectPath, HashMap<OwnedInterfaceName, Properties>) {
        let mut properties = vec![
            ("Address", string("02:00:00:00:00:1A")),
            ("AddressType", string("public")),
            ("Alias", string("Headphones")),
            ("Paired", true.into()),
            ("Class", HEADSET_CLASS.into()),
            ("Adapter", ObjectPath::try_from(adapter).unwrap().into()),
        ];
        properties.extend(changes.iter().cloned());
        object(&format!("{adapter}/{id}"), "org.bluez.Device1", &properties)
    }

    #[test]
    fn a_paired_device_has_its_name_its_class_and_its_adapter() {
        let objects = Objects::from([
            adapter("/org/bluez/hci0", "02:00:00:00:00:01", true),
            device("/org/bluez/hci0", "dev_a", &[]),
        ]);
        let expected = Device {
            name: Some("Headphones".into()),
            class: Some(HEADSET_CLASS),
            adapter: Some([2, 0, 0, 0, 0, 1]),
        };
        assert_eq!(paired(&objects), BTreeMap::from([(HEADSET, expected)]));
        assert_eq!(hyphenated(HEADSET), "02-00-00-00-00-1A");
    }

    #[test]
    fn devices_that_are_not_paired_or_have_a_random_address_are_left_out() {
        for change in [
            ("Paired", false.into()),
            ("AddressType", string("random")),
            ("Address", string("not an address")),
        ] {
            let objects = Objects::from([
                adapter("/org/bluez/hci0", "02:00:00:00:00:01", true),
                device("/org/bluez/hci0", "dev_a", std::slice::from_ref(&change)),
            ]);
            assert!(paired(&objects).is_empty(), "{}", change.0);
        }
    }

    #[test]
    fn a_missing_name_or_class_stays_missing() {
        let objects = Objects::from([
            adapter("/org/bluez/hci0", "02:00:00:00:00:01", true),
            device(
                "/org/bluez/hci0",
                "dev_a",
                &[
                    ("Alias", string("02-00-00-00-00-1A")),
                    ("Class", 0x1f00u32.into()),
                ],
            ),
        ]);
        let device = &paired(&objects)[&HEADSET];
        assert_eq!((&device.name, device.class), (&None, None));
    }

    #[test]
    fn a_device_known_twice_is_listed_once_with_what_either_object_says() {
        let mut nameless = device(
            "/org/bluez/hci0",
            "dev_a",
            &[("Alias", string("02-00-00-00-00-1A"))],
        );
        nameless
            .1
            .values_mut()
            .for_each(|properties| drop(properties.remove("Class")));
        let objects = Objects::from([
            adapter("/org/bluez/hci0", "02:00:00:00:00:01", true),
            nameless,
            device("/org/bluez/hci0", "dev_b", &[]),
        ]);
        let devices = paired(&objects);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[&HEADSET].name.as_deref(), Some("Headphones"));
        assert_eq!(devices[&HEADSET].class, Some(HEADSET_CLASS));
    }

    #[test]
    fn the_classic_bearer_decides_when_it_says_whether_it_is_paired() {
        for (properties, expected) in [
            (vec![], 1),
            (vec![("Paired", true.into())], 1),
            (vec![("Paired", false.into())], 2),
        ] {
            let mut first = device("/org/bluez/hci0", "dev_a", &[]);
            let path = first.0.as_str().to_owned();
            first
                .1
                .extend(object(&path, "org.bluez.Bearer.BREDR1", &properties).1);
            let objects = Objects::from([
                adapter("/org/bluez/hci0", "02:00:00:00:00:01", true),
                adapter("/org/bluez/hci1", "02:00:00:00:00:02", true),
                first,
                device("/org/bluez/hci1", "dev_a", &[]),
            ]);
            assert_eq!(
                paired(&objects)[&HEADSET].adapter,
                Some([2, 0, 0, 0, 0, expected])
            );
        }
    }

    #[test]
    fn a_device_paired_with_two_adapters_uses_the_one_that_is_on() {
        for (first_on, expected) in [(true, 1), (false, 2)] {
            let objects = Objects::from([
                adapter("/org/bluez/hci0", "02:00:00:00:00:01", first_on),
                adapter("/org/bluez/hci1", "02:00:00:00:00:02", true),
                device("/org/bluez/hci0", "dev_a", &[]),
                device("/org/bluez/hci1", "dev_a", &[]),
            ]);
            assert_eq!(
                paired(&objects)[&HEADSET].adapter,
                Some([2, 0, 0, 0, 0, expected])
            );
        }
    }
}
