use crate::error::PluginResult;
use crate::storage::HubStorage;

/// Resolves or generates a persistent workstation ID for this installation.
pub fn get_or_create_workstation_id(storage: &HubStorage) -> PluginResult<String> {
    if let Some(existing) = storage.read_workstation_id() {
        return Ok(existing);
    }

    let id = format!("ws-{}", uuid::Uuid::new_v4());
    storage.write_workstation_id(&id)?;
    Ok(id)
}

/// Builds a compact OS + architecture identifier truncated to 80 characters.
pub fn compact_os_info(client_os_hint: Option<&str>) -> String {
    let raw = match client_os_hint {
        Some(hint) if !hint.trim().is_empty() => hint.trim().to_string(),
        _ => format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH),
    };
    raw.chars().take(80).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn workstation_id_is_persisted() {
        let dir = std::env::temp_dir().join(format!("hub_dev_{}", uuid::Uuid::new_v4()));
        let storage = HubStorage::new(&dir, "test-app").unwrap();

        let id1 = get_or_create_workstation_id(&storage).unwrap();
        let id2 = get_or_create_workstation_id(&storage).unwrap();

        assert!(id1.starts_with("ws-"));
        assert_eq!(id1, id2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn os_info_is_truncated_to_80_chars() {
        let long = "x".repeat(150);
        let out = compact_os_info(Some(&long));
        assert_eq!(out.chars().count(), 80);
    }
}
