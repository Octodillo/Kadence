//! A menu that shows an action is built while it is open (`LazyMenu`).
//!
//! A menu item that shows an action keeps the action's shortcut working
//! under an open dialog for as long as its menu was never opened (see
//! `docs/process/gotchas.md`), so a key pressed in a dialog would edit
//! the project behind it. `tests/keys/PageKeysTest.qml` shows that for
//! the pages' menus; this finds the next menu written the plain way.

use std::path::Path;

/// The lines of `qml` that give an item an action inside a menu that is
/// not the `menu` of a `LazyMenu`, with their line numbers from 1.
fn actions_in_plain_menus(qml: &str) -> Vec<(usize, &str)> {
    // Whether each open block is a menu, and whether it is a lazy one.
    let mut open: Vec<Option<bool>> = Vec::new();
    let mut found = Vec::new();
    for (i, line) in qml.lines().enumerate() {
        let code = line.split("//").next().unwrap_or(line).trim();
        let in_plain_menu = || {
            let menus: Vec<bool> = open.iter().copied().flatten().collect();
            !menus.is_empty() && !menus.contains(&true)
        };
        let gives_action = code.starts_with("action:") || code.contains("{ action:");
        let opens_menu = code.ends_with("Menu {") && !code.ends_with("LazyMenu {");
        if gives_action && (in_plain_menu() || opens_menu) {
            found.push((i + 1, line));
        }
        for c in code.chars() {
            match c {
                '{' => open.push(opens_menu.then(|| code.starts_with("menu:"))),
                '}' => {
                    open.pop();
                }
                _ => {}
            }
        }
    }
    found
}

#[test]
fn the_scan_tells_a_plain_menu_from_a_lazy_one() {
    let plain = "QQC2.Menu {\n    id: m\n    QQC2.MenuItem { action: page.cut }\n    QQC2.Menu {\n        QQC2.MenuItem {\n            action: page.copy\n        }\n    }\n}\n";
    let lines: Vec<usize> = actions_in_plain_menus(plain).iter().map(|f| f.0).collect();
    assert_eq!(lines, [3, 6]);
    let lazy = "LazyMenu {\n    menu: QQC2.Menu {\n        QQC2.MenuItem { action: page.cut }\n        QQC2.Menu {\n            QQC2.MenuItem { action: page.copy }\n        }\n    }\n}\nQQC2.Button {\n    action: page.cut\n}\n";
    assert_eq!(actions_in_plain_menus(lazy), []);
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
            let lines = actions_in_plain_menus(&qml);
            found.extend(
                lines
                    .iter()
                    .map(|(n, line)| format!("{name}:{n}: {}", line.trim())),
            );
        }
    }
    assert!(
        found.is_empty(),
        "menu items that show an action in a menu that is not a LazyMenu's:\n{}",
        found.join("\n")
    );
}
