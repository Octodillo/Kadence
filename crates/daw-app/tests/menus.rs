//! A menu that shows an action is built while it is open (`LazyMenu`).
//!
//! While a menu that shows an action exists and was never opened, the
//! action's shortcut acts under an open dialog (see
//! `docs/process/gotchas.md`), so a key pressed in a dialog edits the
//! project behind it. `tests/keys/PageKeysTest.qml` shows that for the
//! pages' menus; this finds the next menu written the plain way.
//!
//! What it finds, in the files of `qml/`: `action:` given to anything
//! inside a block whose type name ends in `Menu`, and an `Action`
//! declared there, unless that block or one around it is the `menu:` of
//! something (which only a `LazyMenu` has). A menu in a file of its own
//! is found too, so such a file has a `LazyMenu` as its root (as
//! `PointMenu.qml`). It does not find actions given to a menu from
//! outside it (`actions: [...]`, `addAction`), nor a control with an
//! action in a dialog or drawer.

use std::path::Path;

/// `qml` without its comments, and with the text of its strings blanked,
/// line for line.
fn code_of(qml: &str) -> String {
    let mut out = String::with_capacity(qml.len());
    let mut chars = qml.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' | '`' => {
                out.push(c);
                while let Some(d) = chars.next() {
                    match d {
                        '\\' => {
                            chars.next();
                        }
                        d if d == c => break,
                        '\n' => out.push('\n'),
                        _ => {}
                    }
                }
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|d| *d != '\n') {
                    chars.next();
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for d in chars.by_ref() {
                    if last == '*' && d == '/' {
                        break;
                    }
                    if d == '\n' {
                        out.push('\n');
                    }
                    last = d;
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// What a block is to the scan.
#[derive(Clone, Copy, PartialEq)]
enum Block {
    /// A menu that is nothing's `menu:`.
    PlainMenu,
    /// The `menu:` of something.
    LazyMenu,
    Other,
}

/// The line numbers, from 1, where `qml` gives something an action, or
/// declares one, inside a menu that is not the `menu:` of something.
fn actions_in_plain_menus(qml: &str) -> Vec<usize> {
    let code = code_of(qml);
    let mut open: Vec<Block> = Vec::new();
    let mut found = Vec::new();
    // What was written since the last brace, semicolon or line break.
    let mut said = String::new();
    let mut line = 1;
    let in_plain_menu =
        |open: &[Block]| open.contains(&Block::PlainMenu) && !open.contains(&Block::LazyMenu);
    for c in code.chars() {
        match c {
            '{' => {
                let header = said.trim();
                let name = header.rsplit([' ', ':', '.']).next().unwrap_or("");
                let block = if header.starts_with("menu:") {
                    Block::LazyMenu
                } else if name.ends_with("Menu") && name != "LazyMenu" {
                    Block::PlainMenu
                } else {
                    Block::Other
                };
                if name == "Action" && in_plain_menu(&open) {
                    found.push(line);
                }
                open.push(block);
                said.clear();
            }
            '}' => {
                open.pop();
                said.clear();
            }
            ':' => {
                if said.trim() == "action" && in_plain_menu(&open) {
                    found.push(line);
                }
                said.push(c);
            }
            ';' | '\n' => {
                // A block's name may stand alone on the line before its
                // brace.
                let name_alone = !said.contains(':') && !said.trim().contains(' ');
                if c == ';' || !name_alone {
                    said.clear();
                }
                line += usize::from(c == '\n');
            }
            _ => said.push(c),
        }
    }
    found
}

#[test]
fn the_scan_tells_a_plain_menu_from_a_lazy_one() {
    let plain = [
        "QQC2.Menu {\n    id: m\n    QQC2.MenuItem { action: page.cut }\n}",
        "QQC2.Menu {\n    QQC2.Menu {\n        QQC2.MenuItem {\n            action: page.copy\n        }\n    }\n}",
        "QQC2.Menu { QQC2.MenuItem { text: \"x\"; action : a } }",
        "Menu\n{\n    MenuItem { action: a }\n}",
        "QQC2.Menu { id: m\n    QQC2.MenuItem { text: \"a // b\"; action: a }\n}",
        "QQC2.Menu {\n    Kirigami.Action { shortcut: \"M\" }\n}",
        "Item {\n    property Menu m: ClipMenu {\n        QQC2.MenuItem { action: a }\n    }\n}",
    ];
    for qml in plain {
        assert_eq!(actions_in_plain_menus(qml).len(), 1, "{qml}");
    }
    assert_eq!(actions_in_plain_menus(plain[0]), [3]);
    assert_eq!(actions_in_plain_menus(plain[1]), [4]);

    let fine = [
        "LazyMenu {\n    menu: QQC2.Menu {\n        QQC2.MenuItem { action: page.cut }\n        QQC2.Menu {\n            QQC2.MenuItem { action: page.copy }\n        }\n    }\n}",
        "QQC2.Button {\n    action: page.cut\n}",
        "/* QQC2.Menu {\n    QQC2.MenuItem { action: a }\n} */\nItem {}",
        "// QQC2.Menu { QQC2.MenuItem { action: a } }\nItem {}",
        "PointMenu {\n    clipboard: page.clipboard\n    onShapeChosen: (shape) => roll.set(shape)\n}",
        "LazyMenu {\n    id: clipMenu\n    menu: QQC2.Menu {\n        QQC2.MenuItem { action: a }\n    }\n}",
        "QQC2.Menu {\n    QQC2.MenuItem {\n        text: i18nc(\"@action:inmenu\", \"Cut\")\n        onTriggered: page.cut.trigger()\n    }\n}",
    ];
    for qml in fine {
        assert_eq!(actions_in_plain_menus(qml), [], "{qml}");
    }
}

#[test]
fn every_menu_that_shows_an_action_is_built_while_it_is_open() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("qml");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("the qml folder") {
        let path = entry.expect("a file of the qml folder").path();
        if path.extension().is_some_and(|e| e == "qml") {
            let qml = std::fs::read_to_string(&path).expect("a qml file");
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let lines: Vec<&str> = qml.lines().collect();
            for n in actions_in_plain_menus(&qml) {
                found.push(format!("{name}:{n}: {}", lines[n - 1].trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "an action in a menu that is not a LazyMenu's:\n{}",
        found.join("\n")
    );
}
