//! Dil kodları, Türkçe etiketler ve dosya adlarından dil tahmini.

pub const COMMON_LANGUAGES: &[(&str, &str)] = &[
    ("tr", "Türkçe"),
    ("en", "İngilizce"),
    ("de", "Almanca"),
    ("fr", "Fransızca"),
    ("es", "İspanyolca"),
    ("it", "İtalyanca"),
    ("pt", "Portekizce"),
    ("ru", "Rusça"),
    ("ar", "Arapça"),
    ("ja", "Japonca"),
    ("ko", "Korece"),
    ("zh", "Çince"),
    ("nl", "Felemenkçe"),
    ("pl", "Lehçe"),
];

fn language_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "tr" => "Türkçe",
        "en" => "İngilizce",
        "de" => "Almanca",
        "fr" => "Fransızca",
        "es" => "İspanyolca",
        "it" => "İtalyanca",
        "pt" => "Portekizce",
        "ru" => "Rusça",
        "ar" => "Arapça",
        "ja" => "Japonca",
        "ko" => "Korece",
        "zh" => "Çince",
        "nl" => "Felemenkçe",
        "pl" => "Lehçe",
        "sv" => "İsveççe",
        "no" | "nb" => "Norveççe",
        "nn" => "Norveççe (Nynorsk)",
        "da" => "Danca",
        "fi" => "Fince",
        "el" => "Grekçe",
        "he" => "İbranice",
        "hi" => "Hintçe",
        "id" => "Endonezce",
        "cs" => "Çekçe",
        "hu" => "Macarca",
        "ro" => "Romence",
        "uk" => "Ukraynaca",
        "bg" => "Bulgarca",
        "sr" => "Sırpça",
        "hr" => "Hırvatça",
        "sk" => "Slovakça",
        "sl" => "Slovence",
        "fa" => "Farsça",
        "vi" => "Vietnamca",
        "th" => "Tayca",
        "la" => "Latince",
        _ => return None,
    })
}

fn alias(code: &str) -> Option<&'static str> {
    Some(match code {
        "tur" | "turkish" | "türkçe" | "trk" => "tr",
        "eng" | "english" => "en",
        "ger" | "deu" | "german" | "deutsch" => "de",
        "fre" | "fra" | "french" | "francais" | "français" => "fr",
        "spa" | "esp" | "spanish" | "castellano" => "es",
        "ita" | "italian" | "italiano" => "it",
        "por" | "pob" | "portuguese" | "português" => "pt",
        "rus" | "russian" => "ru",
        "ara" | "arabic" => "ar",
        "jpn" | "japanese" => "ja",
        "kor" | "korean" => "ko",
        "chi" | "zho" | "chs" | "cht" | "chinese" => "zh",
        "dut" | "nld" | "dutch" => "nl",
        "pol" | "polish" => "pl",
        "swe" | "swedish" => "sv",
        "nor" | "norwegian" | "nob" => "no",
        "nno" => "nn",
        "dan" | "danish" => "da",
        "fin" | "finnish" => "fi",
        "gre" | "ell" | "greek" => "el",
        "heb" | "hebrew" => "he",
        "hin" | "hindi" => "hi",
        "ind" | "indonesian" => "id",
        "cze" | "ces" | "czech" => "cs",
        "hun" | "hungarian" => "hu",
        "rum" | "ron" | "romanian" => "ro",
        "ukr" | "ukrainian" => "uk",
        "bul" | "bulgarian" => "bg",
        "srp" | "serbian" => "sr",
        "hrv" | "croatian" => "hr",
        "slo" | "slk" | "slovak" => "sk",
        "slv" | "slovenian" => "sl",
        "per" | "fas" | "persian" | "farsi" => "fa",
        "vie" | "vietnamese" => "vi",
        "tha" | "thai" => "th",
        "lat" | "mni" => "la",
        _ => return None,
    })
}

/// 2/3 harfli kod ya da İngilizce adı kısa dile çevirir.
pub fn normalize_language_code(input: &str) -> String {
    let raw = input.trim().to_lowercase().replace('_', "-");
    if raw.is_empty() {
        return "und".into();
    }
    let base = raw.split('-').next().unwrap_or("");
    if base == "und" || base == "unknown" || base == "bilinmiyor" {
        return "und".into();
    }
    if let Some(code) = alias(base) {
        return code.into();
    }
    if language_name(base).is_some() {
        return base.into();
    }
    base.chars().take(2).collect()
}

pub fn language_label(code: &str) -> String {
    let normalized = normalize_language_code(code);
    if normalized == "und" {
        return "Bilinmeyen dil".into();
    }
    language_name(&normalized)
        .map(str::to_string)
        .unwrap_or_else(|| normalized.to_uppercase())
}

/// "Film.tr.forced.srt" / "Show.ENG.srt" gibi eklerden dil ve bayrakları bulur.
pub fn detect_language_tokens(tokens: &[&str]) -> (String, bool, bool) {
    let mut code = "und".to_string();
    let mut forced = false;
    let mut sdh = false;
    for token in tokens {
        let lower = token.trim().to_lowercase();
        if lower.is_empty() {
            continue;
        }
        if lower == "forced" || lower == "zorunlu" {
            forced = true;
            continue;
        }
        if matches!(lower.as_str(), "sdh" | "cc" | "hoh" | "hi") {
            sdh = true;
            continue;
        }
        if code == "und" {
            for part in lower.split(|c: char| !c.is_alphanumeric() && c != 'ç' && c != 'ü' && c != 'ö') {
                if part.len() < 2 {
                    continue;
                }
                let candidate = alias(part)
                    .map(str::to_string)
                    .or_else(|| if language_name(part).is_some() { Some(part.to_string()) } else { None });
                if let Some(found) = candidate {
                    code = found;
                    break;
                }
            }
        }
    }
    (code, forced, sdh)
}
