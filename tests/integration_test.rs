// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use sigmaos_udev_rules::RuleFile;

#[test]
fn rule_file_parse_and_render_roundtrip() {
    // Arrange
    let line = "SUBSYSTEM==\"block\", KERNEL==\"sd*\", MODE=\"0660\"\n";

    // Act
    let rf = RuleFile::parse(line).expect("parse udev rule file");

    // Assert
    assert_eq!(rf.len(), 1);
    let rendered = rf.render();
    assert!(
        rendered.contains("SUBSYSTEM == block"),
        "rendered={rendered}"
    );
}
