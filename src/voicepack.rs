//! The voice pack: the files speech to text needs, fetched once from a GitHub release (`voice-pack-1`) and checked against
//! pinned sizes and sha256 values, so a changed or damaged file is refused. The libraries go in the pack folder and the model
//! files in the model folder (see `voice::pack_dir` and `voice::model_dir`). A file is only ever put in place after its hash
//! matched, so a file with the right size is a verified file.
use crate::download::{self, Fail};
use std::path::PathBuf;

pub const BASE: &str = "https://github.com/roney492/pcpilot/releases/download/voice-pack-1/";

pub struct Item {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// A model file (goes in the model folder) rather than a library (the pack folder).
    pub model: bool,
}

/// The two libraries, the four Microsoft runtime files they need, then the English Small Streaming model.
pub const ITEMS: &[Item] = &[
    Item { name: "moonshine.dll", size: 9746944, sha256: "1d40372b2822b66367ba5fd269fd50ac23d70c145a401960b49e81718f230d24", model: false },
    Item { name: "onnxruntime.dll", size: 14186016, sha256: "dec964ab1ee36cc9b0ae247d13b376627992fc57dec0454354017ab8fd84f1ea", model: false },
    Item { name: "msvcp140.dll", size: 557728, sha256: "0f885b509a685d2bbfa652fed26b5fb31d88fbdab0a978c641d1c7b8aa460aa9", model: false },
    Item { name: "msvcp140_1.dll", size: 35952, sha256: "bfad5aef4c63a669e3c140655cdfdf395b6c979b400a447bd5dcb65ed8826c3d", model: false },
    Item { name: "vcruntime140.dll", size: 124544, sha256: "d5e4d9a3e835fa679450145d6a7d94e36573a509317111904d9b3712c30d9066", model: false },
    Item { name: "vcruntime140_1.dll", size: 49792, sha256: "1f2d41c4aa5db0bc33ebf7b66d72943a817d7ce6cbe880502a9403823633093f", model: false },
    Item { name: "adapter.ort", size: 2870320, sha256: "100d4806a3ba19b739fa9ae5c952e4d5267983090eea4a085e08d3e0bfd6875b", model: true },
    Item { name: "cross_kv.ort", size: 5356496, sha256: "aa0ed033b7065ef744c36dce00228c708b43f2f2410e8ec782a960105c8595f7", model: true },
    Item { name: "decoder_kv.ort", size: 82043616, sha256: "e4fae3869851b861177b5e1619c77ec9262365b2747ec322298d11753e88b38d", model: true },
    Item { name: "decoder_kv_with_attention.ort", size: 81926592, sha256: "c0ddf4a1435752da090b7b7600db416c8e214ff605c4da1fc0bfbdd4b5765c2e", model: true },
    Item { name: "encoder.ort", size: 44148536, sha256: "f61486dc7b017cee99196366dcc977a173f45f2f387b0b7977695d0f0565d234", model: true },
    Item { name: "frontend.model.ort", size: 26992, sha256: "4a8d5ef7e99a5e3011dbf09ffac4176056587f2aec20f885d606b9f55fbed408", model: true },
    Item { name: "frontend.weights.ort", size: 7769416, sha256: "5379f3dfebe849c6cbacf84f0aa7441956f9572efe1720d44aa267e7dff93056", model: true },
    Item { name: "streaming_config.json", size: 512, sha256: "26f02b6afb22d60871a5efd85c3d38e569cc0ddb6c5eb6e93d3260152ae8a47a", model: true },
    Item { name: "tokenizer.bin", size: 249974, sha256: "6884b35fd6377d4c4d32336a0bc152f36b64d1e45b6503683cdc238250a8472d", model: true },
];

pub fn total() -> u64 {
    ITEMS.iter().map(|i| i.size).sum()
}

pub fn url(i: &Item) -> String {
    format!("{BASE}{}", i.name)
}

pub fn path(i: &Item) -> PathBuf {
    (if i.model { crate::voice::model_dir() } else { crate::voice::pack_dir() }).join(i.name)
}

fn complete(i: &Item) -> bool {
    path(i).metadata().is_ok_and(|m| m.len() == i.size)
}

/// Every file is in place at its full size.
pub fn installed() -> bool {
    ITEMS.iter().all(complete)
}

/// Set once every file has matched its sha256 in this run, so a launch checks the pack once (about a second) and not on every use.
static VERIFIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Checks every file against its pinned sha256 and says which one is wrong. A pack folder chosen by hand
/// (`PCPILOT_VOICE_PACK`, `PCPILOT_VOICE_MODEL`, for tests) is taken as it is.
pub fn verify() -> Result<(), String> {
    use std::sync::atomic::Ordering::Relaxed;
    if VERIFIED.load(Relaxed) || std::env::var_os("PCPILOT_VOICE_PACK").is_some() || std::env::var_os("PCPILOT_VOICE_MODEL").is_some() {
        return Ok(());
    }
    for i in ITEMS {
        if download::sha256_of(&path(i)).as_deref() != Some(i.sha256) {
            return Err(format!("the voice file {} is damaged", i.name));
        }
    }
    VERIFIED.store(true, Relaxed);
    Ok(())
}

/// Downloads what is missing, one file at a time, resuming a half-finished one. `progress(done, total, verifying)` counts the
/// whole pack.
pub fn install(mut progress: impl FnMut(u64, u64, bool)) -> Result<(), Fail> {
    VERIFIED.store(false, std::sync::atomic::Ordering::Relaxed);
    let (all, mut before) = (total(), 0u64);
    for i in ITEMS {
        if !complete(i) {
            download::fetch(&url(i), &path(i), i.size, i.sha256, |done, _, verifying| progress(before + done, all, verifying))?;
        }
        before += i.size;
    }
    progress(all, all, false);
    Ok(())
}

/// Deletes the files of the pack (the folders go too when nothing else is in them).
pub fn remove() {
    VERIFIED.store(false, std::sync::atomic::Ordering::Relaxed);
    for i in ITEMS {
        let _ = std::fs::remove_file(path(i));
        let _ = std::fs::remove_file(format!("{}.part", path(i).display()));
    }
    for d in [crate::voice::pack_dir(), crate::voice::model_dir()] {
        let _ = std::fs::remove_dir(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_is_complete_and_well_formed() {
        for i in ITEMS {
            assert_eq!(i.sha256.len(), 64, "{}", i.name);
            assert!(i.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "{}", i.name);
            assert!(i.size > 0 && !i.name.contains(['/', '\\', ' ']), "{}", i.name);
        }
        // the engine needs these by name
        for need in ["moonshine.dll", "onnxruntime.dll", "streaming_config.json", "tokenizer.bin", "encoder.ort"] {
            assert!(ITEMS.iter().any(|i| i.name == need), "{need}");
        }
        assert!(total() > 200_000_000 && total() < 400_000_000);
    }
}
