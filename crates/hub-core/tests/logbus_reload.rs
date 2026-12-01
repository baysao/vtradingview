//! DEBT-057: the boot-time reload path redacts. A raw secret written to the
//! persisted file before a restart must come back masked — `LogBus::new`
//! re-reads the file tail through `LogRing::reload`, which (since 13-01) runs
//! the static `redact` pass. The red-then-green pair is the test itself:
//! removing the `redact(&msg)` call in `reload` fails `re_masks_persisted`.
use hub_core::clock::Clock;
use hub_core::logbus::{file_line, LogBus, LogRing};

/// A raw bearer + a 32-hex secret, exactly the shapes the static set catches.
const RAW: &str = "bearer abc123def456 and key a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4";

fn row_text(bus: &LogBus) -> Vec<String> {
    let snapshot = bus.snapshot(0, false);
    snapshot
        .lines
        .unwrap_or_default()
        .iter()
        .map(|r| r.msg.clone())
        .collect()
}

#[test]
fn re_masks_persisted() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Write the file FIRST (the FileSink path boot reloads): one persisted
    // line carrying the raw secret, in the exact `file_line` format.
    let boot = 1_700_000_000;
    let t_ms = boot * 1000 + 500;
    let line = file_line(&hub_types::logs::LogRow {
        id: 1,
        t: t_ms,
        src: "server".into(),
        lvl: "info".into(),
        msg: format!("configured with {RAW}"),
    });
    let path = dir.path().join("hub.log");
    // Two lines: tail() drops the first as a possibly-partial write (the
    // same skip Python does), so the raw line must not be the only one.
    let header = file_line(&hub_types::logs::LogRow {
        id: 0,
        t: t_ms - 1,
        src: "server".into(),
        lvl: "info".into(),
        msg: "boot".into(),
    });
    std::fs::write(&path, format!("{header}\n{line}\n")).expect("write the raw line");
    // The boot: LogBus::new reads the tail back through reload().
    let bus = LogBus::new(Some(dir.path()), boot, Clock::default());
    let msgs = row_text(&bus);
    assert!(
        msgs.iter().any(|m| m.contains("configured with")),
        "the persisted line came back: {msgs:?}"
    );
    for m in &msgs {
        assert!(
            !m.contains("abc123def456"),
            "the bearer secret survived the reload: {m}"
        );
        assert!(
            !m.contains("a1b2c3d4e5f6"),
            "the 32-hex secret survived the reload: {m}"
        );
        assert!(m.contains("[redacted]"), "masked, not dropped: {m}");
    }
}

/// The ring-level pair: reload masks, and the red-green check proves the
/// masking lives in reload (a redact-free reload would fail re_masks_persisted).
#[test]
fn reload_masks_but_push_content_is_intact() {
    let mut ring = LogRing::new(1_700_000_000);
    ring.reload(vec![(
        1_700_000_000_500,
        "info".into(),
        "server".into(),
        format!("echo {RAW}"),
    )]);
    let snapshot = ring.snapshot(1_700_000_001_000, 0, false);
    let msg = &snapshot.lines.unwrap()[0].msg;
    assert!(msg.contains("[redacted]"), "reload masks: {msg}");
    assert!(!msg.contains("abc123def456"));
}
