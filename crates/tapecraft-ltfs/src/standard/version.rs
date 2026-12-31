//! SNIA LTFS §§2.1, 8.1.2 and 9.2.3. The version of a published document
//! can differ from the version of the XML structures that it defines.
use super::{Result, VERSION};

#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq, Debug)]
pub(super) struct Version(u32, u32, u32);

const BAD: &str = "Invalid LTFS format version.";

impl Version {
    pub const V2_3: Self = Self(2, 3, 0);
    pub const V2_4: Self = Self(2, 4, 0);
    const V2_5: Self = Self(2, 5, 0);

    pub fn parse(value: &str) -> Result<Self> {
        if value == "1.0" {
            return Ok(Self(1, 0, 0));
        }
        let mut parts = value.split('.');
        let mut number = || {
            let digits = parts.next().ok_or(BAD)?;
            if !digits.bytes().all(|c| c.is_ascii_digit()) {
                return Err(BAD);
            }
            digits.parse::<u32>().map_err(|_| BAD)
        };
        let result = Self(number()?, number()?, number()?);
        if parts.next().is_some() {
            return Err(BAD.into());
        }
        Ok(result)
    }

    pub fn supported(value: &str) -> Result<Self> {
        let version = Self::parse(value)?;
        match value {
            "2.2.0" | "2.3.0" | "2.4.0" | VERSION => Ok(version),
            _ => Err("Unsupported LTFS XML version.".into()),
        }
    }

    pub fn output(value: &str) -> Result<(&str, Self)> {
        let value = if value.is_empty() { VERSION } else { value };
        Ok((value, Self::supported(value)?))
    }

    pub fn check_index_fields(self, uses_incrementals: bool, has_lock: bool) -> Result<()> {
        if self < Self::V2_5 && uses_incrementals {
            return Err("Incremental LTFS indexes and pointers require version 2.5.0.".into());
        }
        if self < Self::V2_3 && has_lock {
            return Err("Volume advisory locks require LTFS 2.3.0 or later.".into());
        }
        Ok(())
    }

    pub fn check_open_for_write(self) -> Result<()> {
        if self < Self::V2_4 {
            return Err("The LTFS openforwrite flag requires version 2.4.0 or later.".into());
        }
        Ok(())
    }
}

/// Check the label floor and major version of the preceding index. Within
/// one major version §9.2.3 permits a different published minor or revision.
/// The caller must pass the versions in generation order, across partitions.
pub fn check_index_version(label: &str, previous: Option<&str>, index: &str) -> Result<()> {
    let floor = Version::supported(label)?;
    let current = Version::supported(index)?;
    let prior = previous.map(Version::supported).transpose()?;
    if current < floor || prior.is_some_and(|p| p < floor || p.0 > current.0) {
        return Err("LTFS index version below label or major version downgrade.".into());
    }
    Ok(())
}
