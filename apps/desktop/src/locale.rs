//! How the user's language writes numbers.

/// Whether decimals come after a comma, from the usual environment variables.
pub fn decimal_comma() -> bool {
    ["LC_ALL", "LC_NUMERIC", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .is_some_and(|locale| comma(&locale))
}
fn comma(locale: &str) -> bool {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let (language, region) = name.split_once('_').unwrap_or((name, ""));
    let languages = "af az be bg bs ca cs da de el es et eu fi fo fr fy gl hr hu hy id is it \
        ka kk kl ky lb lt lv mk mn nb nl nn no pl pt ro ru sk sl sq sr sv tr uk uz vi";
    let exceptions = "CH DO GT HN LI MX NI PA PE PR SV US";
    languages.split_whitespace().any(|l| l == language)
        && !exceptions.split_whitespace().any(|r| r == region)
}

#[cfg(test)]
#[test]
fn decimals_follow_the_language_and_region() {
    for locale in ["de_DE.UTF-8", "fr_FR@euro", "es_ES", "nl", "pt_BR.utf8"] {
        assert!(comma(locale), "{locale}");
    }
    for locale in [
        "en_GB.UTF-8",
        "C.UTF-8",
        "POSIX",
        "de_CH",
        "es_MX",
        "ja_JP",
        "",
    ] {
        assert!(!comma(locale), "{locale}");
    }
}
