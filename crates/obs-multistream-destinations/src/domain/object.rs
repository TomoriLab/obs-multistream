//! Serde also accepts positional arrays as struct records. A saved destination must name its
//! fields explicitly, so a schema change can never reinterpret a positional security setting.

use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};
use std::{fmt, marker::PhantomData};

/// Require a named record even for types whose derived deserializer accepts arrays.
pub fn one<'de, T: Deserialize<'de>, D: Deserializer<'de>>(de: D) -> Result<T, D::Error> {
    struct Object<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;
        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("a named JSON object")
        }

        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    de.deserialize_map(Object(PhantomData))
}

/// Require named records for every element of a list.
pub fn list<'de, T: Deserialize<'de>, D: Deserializer<'de>>(de: D) -> Result<Vec<T>, D::Error> {
    #[derive(Deserialize)]
    #[serde(transparent, bound(deserialize = "T: Deserialize<'de>"))]
    struct Item<T>(#[serde(deserialize_with = "one")] T);

    let values = Vec::<Item<T>>::deserialize(de)?;
    Ok(values.into_iter().map(|item| item.0).collect())
}

/// An omitted limit disables enforcement. A present field must contain a complete, named object.
pub(crate) fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    de: D,
) -> Result<Option<T>, D::Error> {
    one(de).map(Some)
}

/// Reject object-shaped enum aliases such as {"auto":null} for string-valued options.
pub(super) fn string_enum<'de, T, D>(de: D) -> Result<T, D::Error>
where
    T: serde::de::DeserializeOwned,
    D: Deserializer<'de>,
{
    use serde::de::IntoDeserializer;
    T::deserialize(String::deserialize(de)?.into_deserializer())
}
