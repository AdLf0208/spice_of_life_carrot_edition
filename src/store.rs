//! The per-player food history: the save's own file and each player's saved attachment.
//!
//! The retired bundle wrote `<world>/solcarrot/foods.tsv` itself. The SDK gives a mod a
//! save-scoped file store instead: `<save>/horizon-mod-data/solcarrot/foods.tsv`, written
//! atomically by the service and copied, backed up and deleted with the save. The bytes are
//! the format [`crate::runtime`] documents, unchanged (`format_store` / `parse_store`).
//!
//! The pin's typed attachment store adds a per-player copy saved in the player's own data
//! (under `horizon:attachments`, `solcarrot:foods`): an online player's history survives the
//! world file being lost. The attachment is online-only (`Holder::Player` is the acting
//! player or an online guest; an absent player is `MissingHolder`), so the file stays the
//! record for players who have not logged in, and the two are merged at login.

use std::collections::BTreeMap;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, ConfigPath, Holder, ServerHost, Tag,
};

use crate::runtime::{FoodHistory, format_store, parse_store};

/// The file's name inside the save's `horizon-mod-data/solcarrot/` folder.
pub const STORE_FILE: &str = "foods.tsv";

/// The per-player copy saved with the player's own data.
///
/// `copy_on_death` keeps the history across a respawn (the file and this copy both hold it;
/// `reset_on_death` clears both explicitly). `sync` stays off: the port's typed sync packet
/// is the history's only transport to clients, so the attachment is never broadcast to the
/// players tracking its holder.
pub static HISTORY: AttachmentType<FoodHistory> = AttachmentType {
    namespace: "solcarrot",
    name: "foods",
    default: FoodHistory::new,
    codec: Some(AttachmentCodec {
        encode: encode_history,
        decode: decode_history,
    }),
    copy_on_death: true,
    sync: false,
};

/// The saved form: one `foods` list of item ids, in the history's sorted order.
fn encode_history(history: &FoodHistory) -> Result<Compound, AttachmentError> {
    let foods = history.iter().map(|id| Tag::String(id.into())).collect();
    Ok([("foods".into(), Tag::List(foods))].into())
}

/// Decode the saved form; anything but a list of strings is refused, never defaulted.
fn decode_history(saved: &Compound) -> Result<FoodHistory, AttachmentError> {
    let Some(Tag::List(foods)) = saved.get(&"foods".into()) else {
        return Err(AttachmentError::Decode);
    };
    let mut ids = Vec::with_capacity(foods.len());
    for food in foods {
        let Tag::String(id) = food else {
            return Err(AttachmentError::Decode);
        };
        ids.push(id.to_string_lossy());
    }
    Ok(FoodHistory::from_ids(ids))
}

/// The player's saved attachment, or why the holder is not resolvable in this hook (the
/// pin's store is per online holder).
pub fn attachment(
    host: &mut dyn ServerHost,
    uuid: u128,
) -> Result<Option<FoodHistory>, AttachmentError> {
    HISTORY.get_existing(host, Holder::Player(uuid))
}

/// Replace the player's saved attachment.
pub fn save_attachment(
    host: &mut dyn ServerHost,
    uuid: u128,
    history: &FoodHistory,
) -> Result<(), AttachmentError> {
    HISTORY.set(host, Holder::Player(uuid), history.clone())
}

/// Every food either store knows: neither a lost world file nor a lost player-data file
/// drops what the other still has.
pub fn merge_histories(file: &FoodHistory, attachment: &FoodHistory) -> FoodHistory {
    FoodHistory::from_ids(file.iter().chain(attachment.iter()).map(str::to_owned))
}

/// The stored histories, by player UUID. A missing, unreadable or malformed file is an
/// empty history, never a failed world open.
pub fn load(host: &dyn ServerHost) -> BTreeMap<u128, FoodHistory> {
    let Ok(path) = ConfigPath::new(STORE_FILE) else {
        return BTreeMap::new();
    };
    match host.world_data_files().read(&path) {
        Ok(bytes) => parse_store(&String::from_utf8_lossy(&bytes)),
        Err(_) => BTreeMap::new(),
    }
}

/// Replace the stored histories. A refused write (no world open any more) loses nothing the
/// previous food's save did not already put on disk.
pub fn save(host: &dyn ServerHost, players: &BTreeMap<u128, FoodHistory>) {
    let Ok(path) = ConfigPath::new(STORE_FILE) else {
        return;
    };
    let _ = host
        .world_data_files()
        .write(&path, format_store(players).as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_codec_roundtrips() {
        let history =
            FoodHistory::from_ids(["minecraft:bread".to_owned(), "minecraft:apple".to_owned()]);
        let saved = encode_history(&history).expect("a history encodes");
        assert_eq!(decode_history(&saved), Ok(history));
        let empty = FoodHistory::default();
        let saved = encode_history(&empty).expect("an empty history encodes");
        assert_eq!(decode_history(&saved), Ok(empty));
    }

    #[test]
    fn the_history_codec_refuses_malformed_data() {
        use mod_api::{AttachmentError, Compound, Tag};
        assert_eq!(
            decode_history(&Compound::new()),
            Err(AttachmentError::Decode),
            "a compound without the foods list is not a history"
        );
        let wrong_tag: Compound = [("foods".into(), Tag::Int(3))].into();
        assert_eq!(decode_history(&wrong_tag), Err(AttachmentError::Decode));
        let wrong_entry: Compound = [("foods".into(), Tag::List(vec![Tag::Int(3)]))].into();
        assert_eq!(decode_history(&wrong_entry), Err(AttachmentError::Decode));
    }

    #[test]
    fn the_attachment_is_the_ports_own_saved_copy() {
        assert_eq!(HISTORY.namespace, "solcarrot");
        assert_eq!(HISTORY.name, "foods");
        assert!(HISTORY.codec.is_some(), "a saved copy needs a codec");
        assert!(
            HISTORY.copy_on_death,
            "a respawn keeps the history unless reset_on_death clears it"
        );
        assert!(
            !HISTORY.sync,
            "the typed sync packet is the history's only transport to clients"
        );
    }

    #[test]
    fn merging_keeps_a_record_from_either_store() {
        let file = FoodHistory::from_ids(["minecraft:apple".to_owned()]);
        let attachment = FoodHistory::from_ids(["minecraft:bread".to_owned()]);
        let merged = merge_histories(&file, &attachment);
        assert!(merged.contains("minecraft:apple"));
        assert!(merged.contains("minecraft:bread"));
        assert_eq!(
            merge_histories(&file, &FoodHistory::default()),
            file,
            "nothing is lost when the attachment is empty"
        );
        assert_eq!(
            merge_histories(&FoodHistory::default(), &attachment),
            attachment,
            "the attachment alone survives a deleted file"
        );
    }
}
