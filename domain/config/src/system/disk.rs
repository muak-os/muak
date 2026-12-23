//! Disk selection configuration.

use serde::{Deserialize, Serialize};

use crate::error::{ConfigError, Result};

/// Disk selector matched either by device path or by matchers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    /// Explicit device path (e.g. `/dev/sda`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Serial number matcher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    /// World wide identifier matcher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wwid: Option<String>,
    /// Model name matcher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Kernel subsystem matcher (e.g. `nvme`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subsystem: Option<String>,
    /// Physical bus path matcher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus_path: Option<String>,
    /// Restrict selection to rotational or non-rotational disks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotational: Option<bool>,
}

/// Validated disk target derived from a [`Selector`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    /// Explicit non-empty device path with no matchers.
    Device(&'a str),
    /// At least one matcher with no device path.
    Matchers(Matchers<'a>),
}

/// Non-empty set of matchers rendered without ownership or allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matchers<'a> {
    serial: Option<&'a str>,
    wwid: Option<&'a str>,
    model: Option<&'a str>,
    subsystem: Option<&'a str>,
    bus_path: Option<&'a str>,
    rotational: Option<bool>,
}

impl<'a> Matchers<'a> {
    /// Serial number matcher.
    #[must_use = "callers must branch on whether a serial matcher is present"]
    pub const fn serial(&self) -> Option<&'a str> {
        self.serial
    }

    /// World wide identifier matcher.
    #[must_use = "callers must branch on whether a wwid matcher is present"]
    pub const fn wwid(&self) -> Option<&'a str> {
        self.wwid
    }

    /// Model name matcher.
    #[must_use = "callers must branch on whether a model matcher is present"]
    pub const fn model(&self) -> Option<&'a str> {
        self.model
    }

    /// Kernel subsystem matcher.
    #[must_use = "callers must branch on whether a subsystem matcher is present"]
    pub const fn subsystem(&self) -> Option<&'a str> {
        self.subsystem
    }

    /// Physical bus path matcher.
    #[must_use = "callers must branch on whether a bus path matcher is present"]
    pub const fn bus_path(&self) -> Option<&'a str> {
        self.bus_path
    }

    /// Rotational disk constraint.
    #[must_use = "callers must branch on whether rotational disks are constrained"]
    pub const fn rotational(&self) -> Option<bool> {
        self.rotational
    }
}

impl Selector {
    /// Creates a selector pinned to an explicit device path.
    #[must_use = "dropping it discards the pinned device"]
    pub fn device<S: Into<String>>(device: S) -> Self {
        Self {
            device: Some(device.into()),
            ..Self::default()
        }
    }

    /// Returns true when the selector constrains no disk at all.
    #[must_use = "callers must branch on whether any disk is constrained"]
    pub fn is_empty(&self) -> bool {
        self.device.is_none() && !self.has_constraint()
    }

    fn matchers(&self) -> [(&'static str, Option<&str>); 5] {
        [
            ("serial", self.serial.as_deref()),
            ("wwid", self.wwid.as_deref()),
            ("model", self.model.as_deref()),
            ("subsystem", self.subsystem.as_deref()),
            ("bus_path", self.bus_path.as_deref()),
        ]
    }

    fn has_matcher(&self) -> bool {
        self.matchers()
            .into_iter()
            .any(|(_, value)| value.is_some())
    }

    fn has_constraint(&self) -> bool {
        self.has_matcher() || self.rotational.is_some()
    }
}

impl<'a> TryFrom<&'a Selector> for Target<'a> {
    type Error = ConfigError;

    fn try_from(selector: &'a Selector) -> Result<Self> {
        if let Some(device) = selector.device.as_deref() {
            return device_target(selector, device);
        }

        matcher_target(selector)
    }
}

fn device_target<'a>(selector: &Selector, device: &'a str) -> Result<Target<'a>> {
    if device.is_empty() {
        return Err(ConfigError::ValidationError(
            "disk device must not be empty".to_owned(),
        ));
    }
    if selector.has_constraint() {
        return Err(ConfigError::ValidationError(
            "disk cannot set both device and matchers".to_owned(),
        ));
    }

    Ok(Target::Device(device))
}

fn matcher_target(selector: &Selector) -> Result<Target<'_>> {
    if !selector.has_constraint() {
        return Err(ConfigError::ValidationError(
            "disk requires a device or at least one matcher".to_owned(),
        ));
    }

    if let Some((name, _)) = selector
        .matchers()
        .into_iter()
        .find(|matcher| matcher.1 == Some(""))
    {
        return Err(ConfigError::ValidationError(format!(
            "disk.{name} matcher must not be empty"
        )));
    }

    Ok(Target::Matchers(Matchers {
        serial: selector.serial.as_deref(),
        wwid: selector.wwid.as_deref(),
        model: selector.model.as_deref(),
        subsystem: selector.subsystem.as_deref(),
        bus_path: selector.bus_path.as_deref(),
        rotational: selector.rotational,
    }))
}

pub(super) fn validate_for_install(selector: &Selector) -> Result<()> {
    Target::try_from(selector).map(|_| ())
}

pub(super) fn validate_immutable(current: &Selector, installed: &Selector) -> Result<()> {
    if current != installed {
        return Err(ConfigError::ValidationError(format!(
            "disk cannot be changed after install (installed: {installed:?}, requested: {current:?})"
        )));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    type Mutation = (&'static str, fn(&mut Selector));

    #[test]
    fn device_constructor_pins_path() {
        // ARRANGE & ACT
        let selector = Selector::device("/dev/sda");

        // ASSERT
        assert_eq!(selector.device.as_deref(), Some("/dev/sda"));
        assert!(!selector.has_matcher());
        assert!(!selector.is_empty());
    }

    #[test]
    fn is_empty_reports_unconstrained_selector() {
        // ARRANGE
        let empty = Selector::default();
        let pinned = Selector::device("/dev/sda");
        let rotational = Selector {
            rotational: Some(false),
            ..Selector::default()
        };

        // ACT & ASSERT
        assert!(empty.is_empty());
        assert!(!pinned.is_empty());
        assert!(!rotational.is_empty());
    }

    #[test]
    fn try_from_accepts_device() {
        // ARRANGE
        let selector = Selector::device("/dev/sda");

        // ACT
        let target = Target::try_from(&selector).unwrap();

        // ASSERT
        assert_eq!(target, Target::Device("/dev/sda"));
    }

    #[test]
    fn try_from_accepts_each_matcher_on_its_own() {
        // ARRANGE
        let cases: [Mutation; 5] = [
            ("serial", |selector| {
                selector.serial = Some("ABC".to_owned());
            }),
            ("wwid", |selector| {
                selector.wwid = Some("naa.5000".to_owned());
            }),
            ("model", |selector| {
                selector.model = Some("Samsung SSD".to_owned());
            }),
            ("subsystem", |selector| {
                selector.subsystem = Some("nvme".to_owned());
            }),
            ("bus_path", |selector| {
                selector.bus_path = Some("pci0000:00".to_owned());
            }),
        ];

        for (name, apply) in cases {
            let mut selector = Selector::default();
            apply(&mut selector);

            // ACT
            let target = Target::try_from(&selector).unwrap();

            // ASSERT
            assert!(matches!(target, Target::Matchers(_)), "{name}");
        }
    }

    #[test]
    fn try_from_accepts_rotational_only() {
        // ARRANGE
        let selector = Selector {
            rotational: Some(false),
            ..Selector::default()
        };

        // ACT
        let target = Target::try_from(&selector).unwrap();

        // ASSERT
        let Target::Matchers(matchers) = target else {
            panic!("rotational selector must produce matchers");
        };
        assert_eq!(matchers.rotational(), Some(false));
        assert_eq!(matchers.serial(), None);
    }

    #[test]
    fn try_from_maps_every_matcher_field() {
        // ARRANGE
        let selector = Selector {
            serial: Some("SN123".to_owned()),
            wwid: Some("naa.5000".to_owned()),
            model: Some("Samsung SSD".to_owned()),
            subsystem: Some("nvme".to_owned()),
            bus_path: Some("pci0000:00".to_owned()),
            rotational: Some(true),
            ..Selector::default()
        };

        // ACT
        let target = Target::try_from(&selector).unwrap();

        // ASSERT
        let Target::Matchers(matchers) = target else {
            panic!("matcher selector must produce matchers");
        };
        assert_eq!(matchers.serial(), Some("SN123"));
        assert_eq!(matchers.wwid(), Some("naa.5000"));
        assert_eq!(matchers.model(), Some("Samsung SSD"));
        assert_eq!(matchers.subsystem(), Some("nvme"));
        assert_eq!(matchers.bus_path(), Some("pci0000:00"));
        assert_eq!(matchers.rotational(), Some(true));
    }

    #[test]
    fn try_from_rejects_empty_selector() {
        // ARRANGE
        let selector = Selector::default();

        // ACT
        let error = Target::try_from(&selector).unwrap_err();

        // ASSERT
        assert!(
            error
                .to_string()
                .contains("requires a device or at least one matcher"),
            "{error}"
        );
    }

    #[test]
    fn try_from_rejects_empty_device() {
        // ARRANGE
        let selector = Selector::device("");

        // ACT
        let error = Target::try_from(&selector).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("disk device"), "{error}");
    }

    #[test]
    fn try_from_rejects_device_with_any_matcher() {
        // ARRANGE
        let cases: [Mutation; 6] = [
            ("serial", |selector| {
                selector.serial = Some("ABC".to_owned());
            }),
            ("wwid", |selector| {
                selector.wwid = Some("naa.5000".to_owned());
            }),
            ("model", |selector| {
                selector.model = Some("Samsung SSD".to_owned());
            }),
            ("subsystem", |selector| {
                selector.subsystem = Some("nvme".to_owned());
            }),
            ("bus_path", |selector| {
                selector.bus_path = Some("pci0000:00".to_owned());
            }),
            ("rotational", |selector| {
                selector.rotational = Some(false);
            }),
        ];

        for (name, apply) in cases {
            let mut selector = Selector::device("/dev/sda");
            apply(&mut selector);

            // ACT
            let error = Target::try_from(&selector).unwrap_err();

            // ASSERT
            assert!(
                error
                    .to_string()
                    .contains("cannot set both device and matchers"),
                "{name}: {error}"
            );
        }
    }

    #[test]
    fn try_from_rejects_empty_matcher_strings() {
        // ARRANGE
        let cases: [Mutation; 5] = [
            ("serial", |selector| {
                selector.serial = Some(String::new());
            }),
            ("wwid", |selector| {
                selector.wwid = Some(String::new());
            }),
            ("model", |selector| {
                selector.model = Some(String::new());
            }),
            ("subsystem", |selector| {
                selector.subsystem = Some(String::new());
            }),
            ("bus_path", |selector| {
                selector.bus_path = Some(String::new());
            }),
        ];

        for (name, apply) in cases {
            let mut selector = Selector::default();
            apply(&mut selector);

            // ACT
            let error = Target::try_from(&selector).unwrap_err();

            // ASSERT
            assert!(
                error.to_string().contains(&format!("disk.{name} matcher")),
                "{name}: {error}"
            );
        }
    }

    #[test]
    fn validate_for_install_accepts_device() {
        // ARRANGE
        let selector = Selector::device("/dev/sda");

        // ACT
        let result = validate_for_install(&selector);

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn validate_for_install_accepts_selector() {
        // ARRANGE
        let selector = Selector {
            serial: Some("ABC?".to_owned()),
            rotational: Some(false),
            ..Selector::default()
        };

        // ACT
        let result = validate_for_install(&selector);

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn validate_for_install_rejects_invalid_selector() {
        // ARRANGE
        let selector = Selector::default();

        // ACT
        let error = validate_for_install(&selector).unwrap_err();

        // ASSERT
        assert!(
            error
                .to_string()
                .contains("requires a device or at least one matcher"),
            "{error}"
        );
    }

    #[test]
    fn validate_immutable_rejects_changed_disk() {
        // ARRANGE
        let installed = Selector::device("/dev/sda");
        let current = Selector::device("/dev/sdb");

        // ACT
        let error = validate_immutable(&current, &installed).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("disk cannot be changed"),
            "{error}"
        );
    }

    #[test]
    fn validate_immutable_accepts_same_disk() {
        // ARRANGE
        let installed = Selector::device("/dev/sda");
        let current = Selector::device("/dev/sda");

        // ACT
        let result = validate_immutable(&current, &installed);

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn rejects_the_removed_role_field() {
        // ARRANGE
        let encoded = "role = \"system\"\ndevice = \"/dev/sda\"";

        // ACT
        let result = toml::from_str::<Selector>(encoded);

        // ASSERT
        assert!(result.is_err(), "role is no longer a known field");
    }
}
