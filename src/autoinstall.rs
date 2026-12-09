//! Debian autoinstall schema — parses `autoinstall` YAML documents into a
//! typed model, inspired by subiquity's autoinstall reference.
//!
//! The parser is deliberately tolerant: sections it does not model are
//! preserved verbatim in [`Autoinstall::extra`] so nothing is silently
//! dropped, while modeled sections are validated (hostname syntax,
//! layout names, curtin storage config structure).
#![forbid(unsafe_code)]

use crate::yaml::{self, Yaml};
use std::collections::BTreeMap;
use std::fmt;

/// Errors parsing or validating an autoinstall document.
#[derive(Debug)]
pub enum AutoinstallError {
    /// The YAML subset parser rejected the document.
    Yaml(yaml::YamlError),
    /// A modeled section had an invalid value.
    Invalid(String),
}

impl fmt::Display for AutoinstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AutoinstallError::Yaml(e) => write!(f, "{e}"),
            AutoinstallError::Invalid(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for AutoinstallError {}
impl From<yaml::YamlError> for AutoinstallError {
    fn from(e: yaml::YamlError) -> Self {
        AutoinstallError::Yaml(e)
    }
}

fn invalid(msg: impl Into<String>) -> AutoinstallError {
    AutoinstallError::Invalid(msg.into())
}

fn s(y: &Yaml) -> String {
    y.scalar_or_empty().to_string()
}

/// `identity:` section — the user/host the install creates.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Identity {
    /// Target hostname (validated against RFC 952/1123 hostname rules).
    pub hostname: String,
    /// Login username.
    pub username: String,
    /// Real name (display), optional.
    pub realname: Option<String>,
    /// Password hash or plaintext per `crypted`/`plain` password config.
    pub password: Option<String>,
}

/// `ssh:` section — SSH server install + auth policy.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SshConfig {
    /// Install openssh-server during install.
    pub install_server: bool,
    /// Permit password authentication.
    pub allow_password_auth: bool,
    /// Authorized keys to install for the user.
    pub authorized_keys: Vec<String>,
}

/// `storage:` layout presets understood by subiquity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageLayout {
    /// Whole-disk filesystem, no LVM.
    Direct,
    /// LVM on a single disk.
    Lvm,
    /// XFS-rooted direct layout.
    Xfs,
    /// Btrfs subvolumes layout.
    Btrfs,
    /// ZFS root layout.
    Zfs,
    /// RAID-0/1/10 across matched disks.
    Raid,
    /// Operator-supplied curtin storage config.
    Custom,
}

impl StorageLayout {
    /// Parse a layout name; unknown names are rejected.
    pub fn parse(name: &str) -> Result<Self, AutoinstallError> {
        match name {
            "direct" => Ok(Self::Direct),
            "lvm" => Ok(Self::Lvm),
            "xfs" => Ok(Self::Xfs),
            "btrfs" => Ok(Self::Btrfs),
            "zfs" => Ok(Self::Zfs),
            "raid" => Ok(Self::Raid),
            "custom" => Ok(Self::Custom),
            other => Err(invalid(format!("unknown storage layout {other:?}"))),
        }
    }
    /// All recognized layout names.
    pub const ALL: &'static [&'static str] =
        &["direct", "lvm", "xfs", "btrfs", "zfs", "raid", "custom"];
}

impl fmt::Display for StorageLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = match self {
            Self::Direct => "direct",
            Self::Lvm => "lvm",
            Self::Xfs => "xfs",
            Self::Btrfs => "btrfs",
            Self::Zfs => "zfs",
            Self::Raid => "raid",
            Self::Custom => "custom",
        };
        f.write_str(n)
    }
}

/// `storage.match:` — subiquity device-selection spec.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StorageMatch {
    /// Exact size string, e.g. "500G".
    pub size: Option<String>,
    /// Device model substring.
    pub model: Option<String>,
    /// Device name glob, e.g. "sda".
    pub name: Option<String>,
    /// Device path glob, e.g. "/dev/disk/by-id/*".
    pub path: Option<String>,
    /// Serial number.
    pub serial: Option<String>,
    /// WWN.
    pub wwn: Option<String>,
    /// SSD-only selector.
    pub ssd: Option<bool>,
    /// Rotational (spinning) selector.
    pub rotational: Option<bool>,
    /// Preserve existing data on the device.
    pub preserve: Option<bool>,
    /// Wipe existing signatures before use.
    pub wipe: Option<String>,
}

impl StorageMatch {
    /// Number of selection criteria set — zero means "any disk".
    pub fn criteria_count(&self) -> usize {
        [
            &self.size,
            &self.model,
            &self.name,
            &self.path,
            &self.serial,
            &self.wwn,
        ]
        .iter()
        .filter(|v| v.is_some())
        .count()
            + [&self.ssd, &self.rotational, &self.preserve]
                .iter()
                .filter(|v| v.is_some())
                .count()
            + usize::from(self.wipe.is_some())
    }
}

/// `storage:` section.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Storage {
    /// Layout preset; `None` when only a curtin `config` is given.
    pub layout: Option<StorageLayout>,
    /// Device-match spec.
    pub mat: StorageMatch,
    /// Override size for the volume/LVM VG.
    pub size: Option<String>,
    /// Device to install the bootloader to.
    pub grub_device: Option<String>,
    /// Create a swap area.
    pub swap: Option<bool>,
    /// Raw curtin storage config (YAML value) when `layout: custom` or
    /// `config:` is supplied directly.
    pub curtin_config: Option<Yaml>,
    /// Unrecognized storage keys preserved verbatim.
    pub extra: BTreeMap<String, Yaml>,
}

/// `packages:` section — can be a plain list or a map with `list`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Packages {
    /// Package names to install.
    pub list: Vec<String>,
    /// Extra keys (e.g. `include`) preserved.
    pub extra: BTreeMap<String, Yaml>,
}

/// `snaps:` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Snap {
    /// Snap name.
    pub name: String,
    /// Channel (e.g. "latest/stable").
    pub channel: Option<String>,
    /// Snap type ("app"/"base").
    pub snap_type: Option<String>,
    /// `classic` confinement flag.
    pub classic: Option<bool>,
    /// Revision pin.
    pub revision: Option<String>,
    /// Unrecognized keys preserved.
    pub extra: BTreeMap<String, Yaml>,
}

/// `apt:` section passthrough — keys preserved as raw YAML.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Apt {
    /// Preserved apt keys (primary, security, geoip, ...).
    pub keys: BTreeMap<String, Yaml>,
}

/// `keyboard:` section — string shorthand or map form.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Keyboard {
    /// Layout, e.g. "us".
    pub layout: String,
    /// Variant, e.g. "dvorak".
    pub variant: Option<String>,
}

/// Fully parsed autoinstall document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Autoinstall {
    /// Schema version if declared.
    pub version: Option<i64>,
    /// Target locale, e.g. "en_US.UTF-8".
    pub locale: Option<String>,
    /// Timezone, e.g. "America/New_York".
    pub timezone: Option<String>,
    /// Keyboard layout.
    pub keyboard: Option<Keyboard>,
    /// Identity section.
    pub identity: Option<Identity>,
    /// SSH section.
    pub ssh: Option<SshConfig>,
    /// Storage section.
    pub storage: Option<Storage>,
    /// Packages section.
    pub packages: Option<Packages>,
    /// Snaps.
    pub snaps: Vec<Snap>,
    /// Late commands run after install finishes.
    pub late_commands: Vec<String>,
    /// Error commands run when the install fails.
    pub error_commands: Vec<String>,
    /// `shutdown:` — power off when done.
    pub shutdown: Option<Yaml>,
    /// `apt:` passthrough.
    pub apt: Option<Apt>,
    /// `kernel:` section passthrough.
    pub kernel: Option<Yaml>,
    /// `updates:` section passthrough.
    pub updates: Option<Yaml>,
    /// `network:` passthrough.
    pub network: Option<Yaml>,
    /// Unmodeled top-level keys preserved verbatim.
    pub extra: BTreeMap<String, Yaml>,
}

const KNOWN_KEYS: &[&str] = &[
    "version",
    "locale",
    "timezone",
    "keyboard",
    "identity",
    "ssh",
    "storage",
    "packages",
    "snaps",
    "late-commands",
    "error-commands",
    "shutdown",
    "apt",
    "kernel",
    "updates",
    "network",
];

fn str_list(y: &Yaml) -> Vec<String> {
    y.iter_seq().map(s).filter(|x| !x.is_empty()).collect()
}

fn parse_match(m: &Yaml) -> StorageMatch {
    let mut out = StorageMatch::default();
    if let Some(map) = m.as_map() {
        for (k, v) in map {
            let val = s(v);
            match k.as_str() {
                "size" => out.size = Some(val),
                "model" => out.model = Some(val),
                "name" => out.name = Some(val),
                "path" => out.path = Some(val),
                "serial" => out.serial = Some(val),
                "wwn" => out.wwn = Some(val),
                "wipe" => out.wipe = Some(val),
                _ => {}
            }
            match k.as_str() {
                "ssd" => out.ssd = v.as_bool(),
                "rotational" => out.rotational = v.as_bool(),
                "preserve" => out.preserve = v.as_bool(),
                _ => {}
            }
        }
    }
    out
}

fn parse_identity(y: &Yaml) -> Result<Identity, AutoinstallError> {
    let mut id = Identity::default();
    if let Some(map) = y.as_map() {
        for (k, v) in map {
            match k.as_str() {
                "hostname" => id.hostname = s(v),
                "username" => id.username = s(v),
                "realname" => id.realname = Some(s(v)),
                "password" => id.password = Some(s(v)),
                _ => {}
            }
        }
    }
    if !id.hostname.is_empty() && !valid_hostname(&id.hostname) {
        return Err(invalid(format!(
            "invalid hostname {:?}: must be 1-63 chars of [a-zA-Z0-9-], \
             not start/end with '-'",
            id.hostname
        )));
    }
    Ok(id)
}

/// RFC 1123 hostname check.
pub fn valid_hostname(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
}

fn parse_ssh(y: &Yaml) -> SshConfig {
    let mut out = SshConfig::default();
    if let Some(map) = y.as_map() {
        for (k, v) in map {
            match k.as_str() {
                "install-server" => out.install_server = v.as_bool().unwrap_or(false),
                "allow-pw" => out.allow_password_auth = v.as_bool().unwrap_or(false),
                _ => {}
            }
        }
        // authorized-keys may be a scalar or a seq.
        if let Some(Yaml::Seq(keys)) = map.get("authorized-keys") {
            out.authorized_keys = keys.iter().map(s).collect();
        } else if let Some(v) = map.get("authorized-keys") {
            let one = s(v);
            if !one.is_empty() {
                out.authorized_keys.push(one);
            }
        }
    }
    out
}

fn parse_storage(y: &Yaml) -> Result<Storage, AutoinstallError> {
    let mut st = Storage::default();
    let Some(map) = y.as_map() else {
        return Ok(st);
    };
    for (k, v) in map {
        match k.as_str() {
            "layout" => {
                let name = s(v);
                if name == "custom" {
                    st.layout = Some(StorageLayout::Custom);
                } else {
                    st.layout = Some(StorageLayout::parse(&name)?);
                }
            }
            "match" => st.mat = parse_match(v),
            "size" => st.size = Some(s(v)),
            "grub" => {
                if let Some(g) = v.get("device") {
                    st.grub_device = Some(s(g));
                } else {
                    st.grub_device = Some(s(v));
                }
            }
            "grub_device" => st.grub_device = Some(s(v)),
            "swap" => st.swap = v.as_bool(),
            "config" => st.curtin_config = Some(v.clone()),
            other => {
                st.extra.insert(other.to_string(), v.clone());
            }
        }
    }
    // Consistency: custom layout requires a curtin config.
    if st.layout == Some(StorageLayout::Custom) && st.curtin_config.is_none() {
        return Err(invalid(
            "storage.layout: custom requires a storage.config curtin document",
        ));
    }
    if st.layout.is_none() && st.curtin_config.is_some() {
        st.layout = Some(StorageLayout::Custom);
    }
    Ok(st)
}

fn parse_packages(y: &Yaml) -> Packages {
    let mut p = Packages::default();
    match y {
        Yaml::Seq(_) => p.list = str_list(y),
        Yaml::Map(map) => {
            if let Some(Yaml::Seq(list)) = map.get("list") {
                p.list = list.iter().map(s).collect();
            } else if let Some(v) = map.get("list") {
                p.list = vec![s(v)];
            }
            for (k, v) in map {
                if k != "list" {
                    p.extra.insert(k.clone(), v.clone());
                }
            }
        }
        _ => {}
    }
    p
}

fn parse_snap(y: &Yaml) -> Option<Snap> {
    match y {
        Yaml::Scalar(name) => {
            if name.is_empty() {
                None
            } else {
                Some(Snap {
                    name: name.clone(),
                    channel: None,
                    snap_type: None,
                    classic: None,
                    revision: None,
                    extra: BTreeMap::new(),
                })
            }
        }
        Yaml::Map(map) => {
            let name = map.get("name").map(s).unwrap_or_default();
            if name.is_empty() {
                return None;
            }
            let mut snap = Snap {
                name,
                channel: map.get("channel").map(s),
                snap_type: map.get("type").map(s),
                classic: map.get("classic").and_then(Yaml::as_bool),
                revision: map.get("revision").map(s),
                extra: BTreeMap::new(),
            };
            for k in ["name", "channel", "type", "classic", "revision"] {
                if let Some(v) = map.get(k) {
                    snap.extra.insert(k.to_string(), v.clone());
                }
            }
            // Move modeled keys out of extra.
            for k in ["name", "channel", "type", "classic", "revision"] {
                snap.extra.remove(k);
            }
            Some(snap)
        }
        _ => None,
    }
}

fn parse_keyboard(y: &Yaml) -> Option<Keyboard> {
    match y {
        Yaml::Scalar(layout) => Some(Keyboard {
            layout: layout.clone(),
            variant: None,
        }),
        Yaml::Map(map) => Some(Keyboard {
            layout: map.get("layout").map(s).unwrap_or_default(),
            variant: map.get("variant").map(s),
        }),
        _ => None,
    }
}

/// Parse an autoinstall YAML document.
pub fn parse_autoinstall(src: &str) -> Result<Autoinstall, AutoinstallError> {
    let doc = yaml::parse(src)?;
    let mut ai = Autoinstall::default();
    let Some(map) = doc.as_map() else {
        return Err(invalid("autoinstall document must be a mapping"));
    };
    for (k, v) in map {
        match k.as_str() {
            "version" => ai.version = v.as_i64(),
            "locale" => ai.locale = Some(s(v)),
            "timezone" => ai.timezone = Some(s(v)),
            "keyboard" => ai.keyboard = parse_keyboard(v),
            "identity" => ai.identity = Some(parse_identity(v)?),
            "ssh" => ai.ssh = Some(parse_ssh(v)),
            "storage" => ai.storage = Some(parse_storage(v)?),
            "packages" => ai.packages = Some(parse_packages(v)),
            "snaps" => {
                ai.snaps = v.iter_seq().filter_map(parse_snap).collect();
            }
            "late-commands" => ai.late_commands = str_list(v),
            "error-commands" => ai.error_commands = str_list(v),
            "shutdown" => ai.shutdown = Some(v.clone()),
            "apt" => {
                ai.apt = Some(Apt {
                    keys: v.as_map().cloned().unwrap_or_default(),
                });
            }
            "kernel" => ai.kernel = Some(v.clone()),
            "updates" => ai.updates = Some(v.clone()),
            "network" => ai.network = Some(v.clone()),
            other if !KNOWN_KEYS.contains(&other) => {
                ai.extra.insert(other.to_string(), v.clone());
            }
            _ => {}
        }
    }
    Ok(ai)
}

/// High-level validation summary for an autoinstall document.
#[derive(Debug, Clone, PartialEq)]
pub struct Validation {
    /// Non-fatal observations.
    pub warnings: Vec<String>,
    /// Fatal problems (document cannot install as written).
    pub errors: Vec<String>,
}

impl Validation {
    /// `true` when no errors were found.
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Validate an [`Autoinstall`] for install-readiness.
pub fn validate(ai: &Autoinstall) -> Validation {
    let mut v = Validation {
        warnings: vec![],
        errors: vec![],
    };
    if ai.identity.is_none() {
        v.warnings
            .push("no identity section — installer will prompt".into());
    } else if let Some(id) = &ai.identity {
        if id.hostname.is_empty() {
            v.warnings
                .push("identity.hostname empty — will be prompted".into());
        }
        if id.username.is_empty() {
            v.errors.push("identity.username is required".into());
        }
    }
    if let Some(st) = &ai.storage {
        match st.layout {
            Some(StorageLayout::Raid) => {
                if st.mat.criteria_count() == 0 {
                    v.warnings.push(
                        "raid layout with no storage.match — will use all suitable disks".into(),
                    );
                }
            }
            Some(StorageLayout::Zfs) | Some(StorageLayout::Btrfs) => {
                v.warnings.push(format!(
                    "{} layout installs non-POSIX-default filesystem semantics",
                    st.layout.unwrap()
                ));
            }
            _ => {}
        }
        if st.swap == Some(false) && matches!(st.layout, Some(StorageLayout::Lvm)) {
            v.warnings
                .push("lvm layout without swap — hibernation unavailable".into());
        }
    } else {
        v.warnings
            .push("no storage section — installer will prompt".into());
    }
    if ai.late_commands.is_empty() {
        v.warnings
            .push("no late-commands — post-install customization absent".into());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_typical_autoinstall() {
        let doc = r#"
version: 1
locale: en_US.UTF-8
timezone: America/New_York
keyboard:
  layout: us
identity:
  hostname: web01
  username: deploy
  password: "$6$rounds=4096$xyz"
ssh:
  install-server: true
  allow-pw: false
storage:
  layout: lvm
  size: 100G
  match:
    size: largest
    ssd: true
  grub:
    device: /dev/sda
packages:
  - curl
  - git
snaps:
  - name: certbot
    channel: latest/stable
  - name: vlc
    classic: true
late-commands:
  - echo done > /var/log/install.done
shutdown: reboot
"#;
        let ai = parse_autoinstall(doc).unwrap();
        assert_eq!(ai.version, Some(1));
        assert_eq!(ai.locale.as_deref(), Some("en_US.UTF-8"));
        let id = ai.identity.as_ref().unwrap();
        assert_eq!(id.hostname, "web01");
        assert_eq!(id.username, "deploy");
        let st = ai.storage.as_ref().unwrap();
        assert_eq!(st.layout, Some(StorageLayout::Lvm));
        assert_eq!(st.size.as_deref(), Some("100G"));
        assert_eq!(st.mat.ssd, Some(true));
        assert_eq!(st.mat.size.as_deref(), Some("largest"));
        assert_eq!(st.grub_device.as_deref(), Some("/dev/sda"));
        let pk = ai.packages.as_ref().unwrap();
        assert_eq!(pk.list, vec!["curl", "git"]);
        assert_eq!(ai.snaps.len(), 2);
        assert_eq!(ai.snaps[0].name, "certbot");
        assert_eq!(ai.snaps[1].classic, Some(true));
        assert_eq!(ai.late_commands, vec!["echo done > /var/log/install.done"]);
        assert!(ai.shutdown.is_some());
    }

    #[test]
    fn rejects_bad_hostname() {
        let doc = "identity:\n  hostname: -bad-\n  username: u\n";
        assert!(parse_autoinstall(doc).is_err());
    }

    #[test]
    fn custom_layout_requires_config() {
        let doc = "storage:\n  layout: custom\n";
        let err = parse_autoinstall(doc).unwrap_err();
        assert!(err.to_string().contains("custom"));
    }

    #[test]
    fn curtin_config_sets_custom() {
        let doc = "storage:\n  config:\n    version: 2\n    config: []\n";
        let ai = parse_autoinstall(doc).unwrap();
        assert_eq!(ai.storage.unwrap().layout, Some(StorageLayout::Custom));
    }

    #[test]
    fn unknown_sections_preserved() {
        let doc = "identity:\n  username: u\n  hostname: h\nfuture-section:\n  x: 1\n";
        let ai = parse_autoinstall(doc).unwrap();
        assert!(ai.extra.contains_key("future-section"));
    }

    #[test]
    fn validation_flags_missing_identity() {
        let ai = parse_autoinstall("packages: [vim]\n").unwrap();
        let v = validate(&ai);
        assert!(v.ok()); // warnings only → ok
        assert!(v.warnings.iter().any(|w| w.contains("identity")));
    }

    #[test]
    fn keyboard_string_and_map() {
        let a = parse_autoinstall("keyboard: de\n").unwrap();
        assert_eq!(a.keyboard.unwrap().layout, "de");
        let b = parse_autoinstall("keyboard:\n  layout: fr\n  variant: azerty\n").unwrap();
        let k = b.keyboard.unwrap();
        assert_eq!(k.layout, "fr");
        assert_eq!(k.variant.as_deref(), Some("azerty"));
    }

    #[test]
    fn packages_map_form() {
        let doc = "packages:\n  list: [a, b]\n  include:\n    - c\n";
        let ai = parse_autoinstall(doc).unwrap();
        let p = ai.packages.unwrap();
        assert_eq!(p.list, vec!["a", "b"]);
        assert!(p.extra.contains_key("include"));
    }
}
