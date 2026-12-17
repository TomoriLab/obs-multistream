use obs_multistream_destinations::{Config, domain::object};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
const MAX_RETIRED: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileError {
    Busy,
    Conflict,
    Invalid,
    Storage,
    Random,
    CleanupRequired,
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Busy => "profile already open",
            Self::Conflict => "stale profile operation",
            Self::Invalid => "invalid profile or settings",
            Self::Storage => "profile storage unavailable",
            Self::Random => "operating system entropy unavailable",
            Self::CleanupRequired => "keychain cleanup required",
        })
    }
}
impl std::error::Error for ProfileError {}
pub(crate) fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        // Formatting into a String cannot fail.
        let _ = write!(&mut result, "{byte:02x}");
    }
    result
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub(crate) reference: String,
    pub(crate) binding: String,
    pub(crate) version: u64,
}

impl std::fmt::Debug for Reference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reference([REDACTED])")
    }
}

impl Reference {
    pub fn reference(&self) -> &str {
        &self.reference
    }
    pub fn binding(&self) -> &str {
        &self.binding
    }
    fn valid(&self, scope: &str) -> bool {
        self.version > 0
            && self.reference.len() == 32
            && self
                .reference
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && self.binding.strip_prefix(scope).is_some_and(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Document {
    pub(crate) scope: String,
    #[serde(deserialize_with = "object::one")]
    pub(crate) config: Config,
    #[serde(deserialize_with = "active_bindings")]
    pub(crate) active: BTreeMap<String, Reference>,
    #[serde(deserialize_with = "object::list")]
    pub(crate) retired: Vec<Reference>,
    pub(crate) last_version: u64,
}

// BTreeMap normally replaces a previous entry on duplicate keys. A binding must be unambiguous.
fn active_bindings<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<BTreeMap<String, Reference>, D::Error> {
    use serde::de::{Error as _, MapAccess, Visitor};

    #[derive(Deserialize)]
    #[serde(transparent)]
    struct NamedReference(#[serde(deserialize_with = "object::one")] Reference);

    struct Active;
    impl<'de> Visitor<'de> for Active {
        type Value = BTreeMap<String, Reference>;
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("unique target credential bindings")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut entries = BTreeMap::new();
            while let Some((id, NamedReference(item))) = map.next_entry()? {
                if entries.insert(id, item).is_some() {
                    return Err(M::Error::custom("duplicate target credential binding"));
                }
            }
            Ok(entries)
        }
    }
    de.deserialize_map(Active)
}

impl Document {
    pub(crate) fn binding(&self, id: &str) -> Option<String> {
        let target = self.config.targets.iter().find(|target| target.id == id)?;
        Some(format!(
            "{}{}",
            self.scope,
            digest(target.binding().as_bytes())
        ))
    }
    pub(crate) fn validate(&self, scope: &str) -> Result<(), ProfileError> {
        self.config.validate().map_err(|_| ProfileError::Invalid)?;
        if self.retired.len() > MAX_RETIRED {
            return Err(ProfileError::CleanupRequired);
        }
        let mut seen = std::collections::HashSet::new();
        let mut versions = std::collections::HashSet::new();
        if self.scope != scope
            || self
                .active
                .iter()
                .any(|(id, item)| self.binding(id).as_ref() != Some(&item.binding))
            || self.active.values().chain(self.retired.iter()).any(|item| {
                !item.valid(scope)
                    || item.version > self.last_version
                    || !versions.insert(item.version)
                    || !seen.insert(&item.reference)
            })
        {
            return Err(ProfileError::Invalid);
        }
        Ok(())
    }
}
