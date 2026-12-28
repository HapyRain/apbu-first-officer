use std::collections::HashSet;
use std::path::PathBuf;

use tj_audio::{effective_char_count, load_manifest};
use tj_core::{ClipId, Priority, SpeechToken, VoicePackId};

const MAX_P0_EFFECTIVE_CHARS: usize = 16;
const MAX_P0_EFFECTIVE_WORDS_EN: usize = 8;

fn p0_word_count(text: &str) -> usize {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .count()
}

fn manifest_path(pack_dir: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("assets")
        .join("voicepacks")
        .join(pack_dir)
        .join("manifest.toml")
}

fn assert_pack_coverage(pack_dir: &str, expected_pack_id: VoicePackId) {
    let path = manifest_path(pack_dir);
    let manifest = load_manifest(&path)
        .unwrap_or_else(|e| panic!("failed to load manifest {}: {e}", path.display()));

    assert_eq!(
        manifest.pack.id, expected_pack_id,
        "manifest pack.id mismatch in {pack_dir}"
    );
    assert_eq!(
        manifest.clips.len(),
        ClipId::COUNT,
        "{pack_dir} clip count {} != ClipId::COUNT {}",
        manifest.clips.len(),
        ClipId::COUNT
    );

    let expected: HashSet<ClipId> = ClipId::ALL.iter().copied().collect();
    let mut seen = HashSet::with_capacity(manifest.clips.len());
    for entry in &manifest.clips {
        assert!(
            seen.insert(entry.id),
            "{pack_dir} contains duplicate ClipId `{}`",
            entry.id.as_str()
        );
        assert!(
            !entry.variants.is_empty(),
            "{pack_dir} clip `{}` has zero variants",
            entry.id.as_str()
        );

        let is_p0 = entry.id.policy().priority == Priority::P0Critical;
        if let Some(prio_str) = entry.priority.as_deref() {
            let expected_prio = match entry.id.policy().priority {
                Priority::P0Critical => "p0",
                Priority::P1High => "p1",
                Priority::P2Normal => "p2",
                Priority::P3Low => "p3",
            };
            assert_eq!(
                prio_str, expected_prio,
                "{pack_dir} clip `{}` priority drift: manifest={prio_str}, policy={expected_prio}",
                entry.id.as_str()
            );
        }
        for (idx, text) in entry.variants.iter().enumerate() {
            assert!(
                !text.trim().is_empty(),
                "{pack_dir} clip `{}` variant #{idx} is empty",
                entry.id.as_str()
            );
            if is_p0 {
                if expected_pack_id == VoicePackId::ProNavEn {
                    let words = p0_word_count(text);
                    assert!(
                        words <= MAX_P0_EFFECTIVE_WORDS_EN,
                        "{pack_dir} P0 clip `{}` variant #{idx} has {words} words (max {MAX_P0_EFFECTIVE_WORDS_EN}): `{text}`",
                        entry.id.as_str()
                    );
                } else {
                    let len = effective_char_count(text);
                    assert!(
                        len <= MAX_P0_EFFECTIVE_CHARS,
                        "{pack_dir} P0 clip `{}` variant #{idx} has {len} effective chars (max {MAX_P0_EFFECTIVE_CHARS}): `{text}`",
                        entry.id.as_str()
                    );
                }
            }
        }
    }

    let missing: Vec<&'static str> = expected
        .difference(&seen)
        .map(|id| id.as_str())
        .collect();
    let extra: Vec<&'static str> = seen
        .difference(&expected)
        .map(|id| id.as_str())
        .collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "{pack_dir} coverage mismatch: missing={missing:?}, extra={extra:?}"
    );
}

#[test]
fn pro_nav_manifest_has_exact_coverage_and_p0_limits() {
    assert_pack_coverage("pro_nav", VoicePackId::ProNav);
    let manifest = load_manifest(manifest_path("pro_nav")).unwrap();
    let expected = tj_core::pro_nav_token_ids();
    let seen: HashSet<SpeechToken> = manifest.tokens.iter().map(|t| t.id.clone()).collect();
    assert_eq!(
        seen, expected,
        "pro_nav manifest must cover all {} canonical speech tokens",
        expected.len()
    );
    let expected_map: std::collections::HashMap<&str, &str> = tj_core::pro_nav_token_catalog()
        .iter()
        .map(|(id, txt)| (id.as_str(), txt.as_str()))
        .collect();
    for tok in &manifest.tokens {
        assert_eq!(
            tok.text.as_str(),
            expected_map[tok.id.as_str()],
            "pro_nav token `{}` text drift vs tj_core catalog",
            tok.id.as_str()
        );
    }
}

#[test]
fn pro_nav_en_manifest_has_exact_coverage_and_p0_limits() {
    assert_pack_coverage("pro_nav_en", VoicePackId::ProNavEn);
    let manifest = load_manifest(manifest_path("pro_nav_en")).unwrap();
    let expected = tj_core::pro_nav_token_ids();
    let seen: HashSet<SpeechToken> = manifest.tokens.iter().map(|t| t.id.clone()).collect();
    assert_eq!(
        seen, expected,
        "pro_nav_en manifest must cover all {} canonical speech tokens",
        expected.len()
    );
    let expected_map: std::collections::HashMap<&str, &str> = tj_core::pro_nav_en_token_catalog()
        .iter()
        .map(|(id, txt)| (id.as_str(), txt.as_str()))
        .collect();
    for tok in &manifest.tokens {
        assert_eq!(
            tok.text.as_str(),
            expected_map[tok.id.as_str()],
            "pro_nav_en token `{}` text drift vs tj_core catalog",
            tok.id.as_str()
        );
    }
}

#[test]
fn meme_copilot_manifest_has_exact_coverage_and_p0_limits() {
    assert_pack_coverage("meme_copilot", VoicePackId::MemeCopilot);
}
