// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for preseed parser and answer-file validation.
//! Pattern: Arrange -> Act -> Assert (AAA).

use preseed::{parse_preseed, Preseed, PreseedError};

#[test]
fn parses_valid_debian_preseed_file() {
    // Arrange
    let raw = "# SigmaOS preseed\n\
               d-i debian-installer/locale string en_US.UTF-8\n\
               d-i netcfg/get_hostname string sigmaos\n\
               d-i hw-detect/load_firmware boolean true\n\
               tasksel tasksel/first multiselect standard, xfce-desktop\n";

    // Act
    let parsed = Preseed::parse(raw).expect("valid preseed");

    // Assert
    assert_eq!(parsed.entries().len(), 4);
    assert_eq!(
        parsed
            .get("d-i", "netcfg/get_hostname")
            .map(|e| e.value.as_str()),
        Some("sigmaos")
    );
    assert_eq!(
        parsed
            .get("d-i", "hw-detect/load_firmware")
            .map(|e| e.value.as_str()),
        Some("true")
    );
    assert_eq!(parse_preseed(raw).unwrap().len(), 4);
}

#[test]
fn rejects_malformed_lines_and_bad_questions() {
    // Arrange
    let malformed = "d-i only_two_fields\n";
    let bad_question = "d-i bad;question boolean true\n";

    // Act
    let r1 = Preseed::parse(malformed);
    let r2 = Preseed::parse(bad_question);

    // Assert
    assert!(matches!(r1, Err(PreseedError::Malformed { .. })));
    assert!(matches!(r2, Err(PreseedError::BadQuestion { .. })));
}
