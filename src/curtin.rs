//! Curtin storage config — parses curtin's `storage.config` row format
//! (version 2/3 style: `[id, type, ...refs, attrs]` rows) into typed
//! structures with dependency-order validation, inspired by curtin's
//! storage config schema.
#![forbid(unsafe_code)]

use crate::yaml::{self, Yaml};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Errors parsing or validating a curtin storage config.
#[derive(Debug)]
pub enum CurtinError {
    /// YAML subset parser error.
    Yaml(yaml::YamlError),
    /// Structural problem in the storage config.
    Invalid(String),
}

impl fmt::Display for CurtinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CurtinError::Yaml(e) => write!(f, "{e}"),
            CurtinError::Invalid(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for CurtinError {}
impl From<yaml::YamlError> for CurtinError {
    fn from(e: yaml::YamlError) -> Self {
        CurtinError::Yaml(e)
    }
}

fn invalid(msg: impl Into<String>) -> CurtinError {
    CurtinError::Invalid(msg.into())
}

/// Curtin storage-config schema versions we understand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurtinVersion {
    /// Legacy single-disk schema (version 1).
    V1,
    /// Row-based schema (version 2).
    V2,
    /// Row-based schema with additional device types (version 3).
    V3,
}

impl CurtinVersion {
    /// Parse a version number.
    pub fn parse(v: i64) -> Result<Self, CurtinError> {
        match v {
            1 => Ok(Self::V1),
            2 => Ok(Self::V2),
            3 => Ok(Self::V3),
            other => Err(invalid(format!(
                "unsupported curtin storage version {other}"
            ))),
        }
    }
}

/// Curtin row types (storage device kinds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowKind {
    /// `disk` — a physical disk.
    Disk,
    /// `partition` — a partition on a disk/raid/lvm member.
    Partition,
    /// `raid` — a RAID device.
    Raid,
    /// `lvm_vg` — an LVM volume group.
    LvmVg,
    /// `lvm_lv` — an LVM logical volume.
    LvmLv,
    /// `bcache` — a bcache pair.
    Bcache,
    /// `dm_crypt` — a LUKS/dm-crypt device.
    DmCrypt,
    /// `zpool`/`zfs` — ZFS vdev/dataset.
    Zfs,
    /// `format` — filesystem creation on a device.
    Format,
    /// `mount` — mount a formatted device.
    Mount,
    /// `flag` — curtin control flag (e.g. boot flag).
    Flag,
    /// Any other curtin-emitted type, preserved verbatim.
    Other(String),
}

impl RowKind {
    /// Parse a curtin row type string.
    pub fn parse(s: &str) -> Self {
        match s {
            "disk" => Self::Disk,
            "partition" => Self::Partition,
            "raid" => Self::Raid,
            "lvm_vg" => Self::LvmVg,
            "lvm_lv" => Self::LvmLv,
            "bcache" => Self::Bcache,
            "dm_crypt" => Self::DmCrypt,
            "zpool" | "zfs" | "dataset" => Self::Zfs,
            "format" => Self::Format,
            "mount" => Self::Mount,
            "flag" => Self::Flag,
            other => Self::Other(other.to_string()),
        }
    }
    /// Whether this row consumes (references) earlier row ids.
    pub fn references_parent(&self) -> bool {
        matches!(
            self,
            Self::Partition
                | Self::Raid
                | Self::LvmVg
                | Self::LvmLv
                | Self::Bcache
                | Self::DmCrypt
                | Self::Zfs
                | Self::Format
                | Self::Mount
        )
    }
}

/// One curtin storage row: `[id, type, ...positional-refs, attrs]`.
#[derive(Debug, Clone, PartialEq)]
pub struct CurtinRow {
    /// Row id referenced by later rows.
    pub id: String,
    /// Row kind.
    pub kind: RowKind,
    /// Positional string args (device paths, member ids, filesystem names)
    /// that are not ids of earlier rows.
    pub args: Vec<String>,
    /// Named attributes (size, wipe, fstype, mountpoint, ...).
    pub attrs: BTreeMap<String, Yaml>,
}

impl CurtinRow {
    /// All candidate row-id references: positional args plus id-valued
    /// attributes (`volume`, `device`, `parent`, `vg`, `lv`, `members`,
    /// `devices`). Device paths like `/dev/sda` are included too — the
    /// caller decides which strings are actually row ids.
    pub fn refs(&self) -> Vec<String> {
        let mut deps = self.args.clone();
        for key in ["volume", "device", "parent", "vg", "lv"] {
            if let Some(Yaml::Scalar(v)) = self.attrs.get(key) {
                deps.push(v.clone());
            }
        }
        for key in ["members", "devices"] {
            if let Some(Yaml::Seq(items)) = self.attrs.get(key) {
                for m in items.iter() {
                    deps.push(m.scalar_or_empty().to_string());
                }
            }
        }
        deps.sort();
        deps.dedup();
        deps
    }
    /// Attribute as string.
    pub fn attr_str(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).and_then(Yaml::as_scalar)
    }
    /// Attribute as bool.
    pub fn attr_bool(&self, key: &str) -> Option<bool> {
        self.attrs.get(key).and_then(Yaml::as_bool)
    }
}

/// A parsed curtin `storage:` config document.
#[derive(Debug, Clone, PartialEq)]
pub struct CurtinStorage {
    /// Schema version.
    pub version: CurtinVersion,
    /// Rows in declaration order.
    pub rows: Vec<CurtinRow>,
}

impl CurtinStorage {
    /// Parse a curtin storage config from YAML text.
    pub fn parse(src: &str) -> Result<Self, CurtinError> {
        let doc = yaml::parse(src)?;
        let map = doc
            .as_map()
            .ok_or_else(|| invalid("curtin storage config must be a mapping"))?;
        let version_y = map
            .get("version")
            .and_then(Yaml::as_i64)
            .ok_or_else(|| invalid("curtin storage config missing 'version'"))?;
        let version = CurtinVersion::parse(version_y)?;
        let config_y = map
            .get("config")
            .ok_or_else(|| invalid("curtin storage config missing 'config'"))?;
        let rows_y = config_y
            .as_seq()
            .ok_or_else(|| invalid("curtin 'config' must be a sequence of rows"))?;
        let mut rows = Vec::with_capacity(rows_y.len());
        for (i, ry) in rows_y.iter().enumerate() {
            rows.push(parse_row(ry, i + 1)?);
        }
        Ok(Self { version, rows })
    }

    /// Parse a curtin config already reduced to its `storage:` section.
    pub fn parse_storage_section(y: &Yaml) -> Result<Self, CurtinError> {
        let map = y
            .as_map()
            .ok_or_else(|| invalid("curtain storage section must be a mapping"))?;
        let version_y = map
            .get("version")
            .and_then(Yaml::as_i64)
            .ok_or_else(|| invalid("curtain storage missing 'version'"))?;
        let version = CurtinVersion::parse(version_y)?;
        let config_y = map
            .get("config")
            .ok_or_else(|| invalid("curtain storage missing 'config'"))?;
        let rows_y = config_y
            .as_seq()
            .ok_or_else(|| invalid("curtain 'config' must be a sequence"))?;
        let mut rows = Vec::with_capacity(rows_y.len());
        for (i, ry) in rows_y.iter().enumerate() {
            rows.push(parse_row(ry, i + 1)?);
        }
        Ok(Self { version, rows })
    }

    /// Rows by id.
    pub fn by_id(&self) -> BTreeMap<&str, &CurtinRow> {
        self.rows.iter().map(|r| (r.id.as_str(), r)).collect()
    }

    /// Validate row ordering and references. Returns problems found —
    /// curtin requires a row's dependencies to be declared earlier.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut ids: BTreeSet<String> = BTreeSet::new();
        for r in &self.rows {
            if !ids.insert(r.id.clone()) {
                problems.push(format!("duplicate row id {:?}", r.id));
            }
        }
        let all_ids: BTreeSet<&str> = self.rows.iter().map(|r| r.id.as_str()).collect();
        for (i, row) in self.rows.iter().enumerate() {
            // A ref is a row dependency iff it names another row's id;
            // it must have been declared earlier (curtin ordering rule).
            for dep in row.refs() {
                if all_ids.contains(dep.as_str()) && !seen.contains(dep.as_str()) {
                    problems.push(format!(
                        "row {} ({:?}): dependency {dep:?} not declared before it",
                        i + 1,
                        row.kind
                    ));
                }
            }
            // Type-specific checks.
            match row.kind {
                RowKind::Partition => {
                    if row.attr_str("size").is_none() && row.args.is_empty() {
                        problems.push(format!(
                            "row {} (partition {:?}): no size or positional args",
                            i + 1,
                            row.id
                        ));
                    }
                }
                RowKind::Format => {
                    let fs = row
                        .attr_str("fstype")
                        .or_else(|| row.args.last().map(String::as_str));
                    if fs.is_none() {
                        problems.push(format!("row {} (format {:?}): no fstype", i + 1, row.id));
                    }
                }
                RowKind::Mount => {
                    if row.attr_str("mountpoint").is_none() {
                        problems.push(format!("row {} (mount {:?}): no mountpoint", i + 1, row.id));
                    }
                }
                RowKind::Raid => {
                    let members =
                        row.attr_str("raidlevel").map(|_| ()).is_none() && row.args.len() < 2;
                    if members {
                        problems.push(format!(
                            "row {} (raid {:?}): fewer than 2 member args",
                            i + 1,
                            row.id
                        ));
                    }
                }
                _ => {}
            }
            seen.insert(row.id.as_str());
        }
        problems
    }

    /// Filesystems that will be created (format rows).
    pub fn formats(&self) -> Vec<(&str, &str)> {
        self.rows
            .iter()
            .filter(|r| r.kind == RowKind::Format)
            .map(|r| {
                let fs = r
                    .attr_str("fstype")
                    .or_else(|| r.args.last().map(String::as_str))
                    .unwrap_or("?");
                (r.id.as_str(), fs)
            })
            .collect()
    }

    /// Mount points that will be created.
    pub fn mounts(&self) -> Vec<(&str, &str)> {
        self.rows
            .iter()
            .filter(|r| r.kind == RowKind::Mount)
            .map(|r| {
                let mp = r.attr_str("mountpoint").unwrap_or("?");
                (r.id.as_str(), mp)
            })
            .collect()
    }
}

/// Parse one curtin row: a sequence `[id, type, ...rest]`.
fn parse_row(y: &Yaml, idx: usize) -> Result<CurtinRow, CurtinError> {
    let seq = y
        .as_seq()
        .ok_or_else(|| invalid(format!("curtin row {idx} is not a sequence")))?;
    if seq.len() < 2 {
        return Err(invalid(format!(
            "curtin row {idx} has fewer than 2 elements"
        )));
    }
    let id = seq[0].scalar_or_empty().to_string();
    if id.is_empty() {
        return Err(invalid(format!("curtin row {idx} has empty id")));
    }
    let kind_s = seq[1].scalar_or_empty();
    let kind = RowKind::parse(kind_s);
    let mut args = Vec::new();
    let mut attrs = BTreeMap::new();
    for item in &seq[2..] {
        match item {
            Yaml::Map(m) => {
                for (k, v) in m {
                    attrs.insert(k.clone(), v.clone());
                }
            }
            Yaml::Scalar(sv) => args.push(sv.clone()),
            Yaml::Seq(items) => {
                // Positional list, e.g. raid devices `[disk0, disk1]`.
                for it in items {
                    let v = it.scalar_or_empty();
                    if v.is_empty() {
                        return Err(invalid(format!(
                            "curtin row {idx}: non-scalar in positional list"
                        )));
                    }
                    args.push(v.to_string());
                }
            }
            other => {
                return Err(invalid(format!(
                    "curtin row {idx}: unsupported element type {other:?}"
                )));
            }
        }
    }
    Ok(CurtinRow {
        id,
        kind,
        args,
        attrs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURTIN: &str = r#"
version: 2
config:
- - disk0
  - disk
  - /dev/sda
  - {}
- - part-0
  - partition
  - disk0
  - {size: 512M, wipe: superblock-signature}
- - part-1
  - partition
  - disk0
  - {size: -1, flag: boot}
- - format-0
  - format
  - part-0
  - {fstype: ext4}
- - format-1
  - format
  - part-1
  - {fstype: ext4}
- - mount-0
  - mount
  - format-0
  - {mountpoint: /}
- - mount-1
  - mount
  - format-1
  - {mountpoint: /boot}
"#;

    #[test]
    fn parses_rows() {
        let c = CurtinStorage::parse(CURTIN).unwrap();
        assert_eq!(c.version, CurtinVersion::V2);
        assert_eq!(c.rows.len(), 7);
        assert_eq!(c.rows[0].id, "disk0");
        assert_eq!(c.rows[0].kind, RowKind::Disk);
        assert_eq!(c.rows[0].args, vec!["/dev/sda"]);
        assert_eq!(c.rows[3].kind, RowKind::Format);
        assert_eq!(c.rows[3].attr_str("fstype"), Some("ext4"));
        assert_eq!(c.rows[5].attr_str("mountpoint"), Some("/"));
    }

    #[test]
    fn validates_clean_config() {
        let c = CurtinStorage::parse(CURTIN).unwrap();
        let problems = c.validate();
        assert!(problems.is_empty(), "problems: {problems:?}");
    }

    #[test]
    fn detects_forward_reference() {
        let bad = r#"
version: 2
config:
- - part-0
  - partition
  - disk0
  - {size: 1G}
- - disk0
  - disk
  - /dev/sda
  - {}
"#;
        let c = CurtinStorage::parse(bad).unwrap();
        let problems = c.validate();
        assert!(problems.iter().any(|p| p.contains("disk0")));
    }

    #[test]
    fn formats_and_mounts() {
        let c = CurtinStorage::parse(CURTIN).unwrap();
        let f = c.formats();
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].1, "ext4");
        assert_eq!(c.mounts().len(), 2);
    }

    #[test]
    fn block_map_attrs() {
        // curtin also emits attrs as a block map under the row.
        let doc = r#"
version: 2
config:
- - disk0
  - disk
  - /dev/sda
  - {}
- - part-0
  - partition
  - disk0
  - size: 10G
    wipe: zero
"#;
        let c = CurtinStorage::parse(doc).unwrap();
        let row = &c.rows[1];
        assert_eq!(row.attr_str("size"), Some("10G"));
        assert_eq!(row.attr_str("wipe"), Some("zero"));
    }

    #[test]
    fn rejects_missing_version() {
        assert!(CurtinStorage::parse("config: []\n").is_err());
    }

    #[test]
    fn raid_row() {
        let doc = r#"
version: 3
config:
- - disk0
  - disk
  - /dev/sda
  - {}
- - disk1
  - disk
  - /dev/sdb
  - {}
- - raid0
  - raid
  - [disk0, disk1]
  - {raidlevel: 1}
"#;
        let c = CurtinStorage::parse(doc).unwrap();
        let raid = &c.rows[2];
        assert_eq!(raid.kind, RowKind::Raid);
        assert_eq!(raid.attr_str("raidlevel"), Some("1"));
    }
}
