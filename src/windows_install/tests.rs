use super::*;

#[test]
fn first_install_uses_existing_store_directory_only() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let local = temp.path();
    assert!(terminal(local, false).is_err());
    let file = local.join(LOCATIONS[0]);
    let parent = file.parent().unwrap();
    fs::create_dir_all(parent)?;
    assert!(terminal(local, true).is_err());
    assert!(!file.exists());
    terminal(local, false)?;
    terminal(local, true)?;
    assert_eq!(fs::read_dir(parent)?.count(), 1);
    Ok(())
}

#[test]
fn preserves_jsonc_and_combined_shortcuts() -> Result<()> {
    let input = concat!(
        "\u{feff}",
        r#"{
        // user customizations
        "name": "日本語 https://host/\"/*abc*/",
        "keybindings": [
            {"id": "paste", "keys": ["Ctrl+V", "ctrl+shift+v"]},
            {"keys":"alt+ENTER", "id": "fullScreen"},
            /* unrelated */ {"id":"copy", "keys":"ctrl+c"},
        ],
    }"#
    );
    let updated = configure(input)?;
    assert!(updated.starts_with(input.split("\"keybindings\"").next().unwrap()));
    assert!(updated.contains(r#"/* unrelated */ {"id":"copy", "keys":"ctrl+c"}"#));
    assert!(updated.contains(r#""id": "paste", "keys": ["ctrl+shift+v"]"#));
    assert_eq!(updated.matches("\"unbound\"").count(), 2);
    assert_eq!(configure(&updated)?, updated);
    Ok(())
}

#[test]
fn handles_fresh_and_legacy_settings_and_trailing_commas() -> Result<()> {
    for text in [
        "{}",
        r#"{"keybindings": [/*empty*/], "actions": []}"#,
        r#"{"actions":[{"command":"paste","keys":"ctrl+v"}]}"#,
        r#"{"actions":[{"command":{"action":"paste"},"keys":["alt+enter","ctrl+v"]}]}"#,
        r#"{"profiles":{"list":[]}, "actions":[{"command":"paste","id":"user.paste"}],}"#,
        r#"{"keybindings":[{"keys":"ctrl+v","id":null}]}"#,
    ] {
        let updated = configure(text)?;
        assert!(updated.contains("ctrl+v") && updated.contains("alt+enter"));
        assert!(!updated.contains(r#""command":"paste","keys":"ctrl+v""#));
        assert_eq!(configure(&updated)?, updated);
    }
    Ok(())
}

#[test]
fn setup_backs_up_once_and_check_does_not_write() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let local = temp.path();
    let file = local.join(LOCATIONS[0]);
    let orig = r#"{"keybindings":[{"id":"paste","keys":"ctrl+v"}]}"#;
    put(&file, orig.as_bytes(), false)?;
    assert!(terminal(local, true).is_err());
    assert!(!local.join(PROFILE).exists());
    assert_eq!(fs::read_to_string(&file)?, orig);
    terminal(local, false)?;
    terminal(local, false)?;
    terminal(local, true)?;
    let items = fs::read_dir(file.parent().unwrap())?.collect::<std::io::Result<Vec<_>>>()?;
    assert_eq!(items.len(), 2);
    let backup = items.iter().find(|p| p.path() != file).unwrap();
    assert_eq!(fs::read_to_string(backup.path())?, orig);
    Ok(())
}

#[test]
fn malformed_settings_and_foreign_fragments_are_untouched() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let local = temp.path();
    let file = local.join(LOCATIONS[1]);
    for malformed in ["{", "[]", "{/*", r#"{"keybindings":false}"#] {
        put(&file, malformed.as_bytes(), true)?;
        assert!(terminal(local, false).is_err());
        assert_eq!(fs::read_to_string(&file)?, malformed);
        assert!(!local.join(PROFILE).exists());
    }
    put(&file, b"{}", true)?;
    put(&local.join(PROFILE), b"{}", false)?;
    assert!(terminal(local, false).is_err());
    assert_eq!(fs::read_to_string(file)?, "{}");
    Ok(())
}
