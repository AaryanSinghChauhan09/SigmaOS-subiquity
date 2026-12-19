// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use subiquity::autoinstall::{parse_autoinstall, valid_hostname};

#[test]
fn valid_hostname_and_parse_autoinstall_work() {
    // Arrange
    let yaml = "version: 1\nidentity:\n  hostname: sigmaos\n  username: sigma\n";

    // Act
    let parsed = parse_autoinstall(yaml).expect("parse autoinstall");

    // Assert
    assert!(valid_hostname("sigmaos-trixie"));
    assert!(!valid_hostname("bad_host!"));
    assert_eq!(parsed.version, Some(1));
}
