use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/rustyard.ico");
    println!("cargo:rerun-if-changed=assets/rustyard.manifest");
    println!("cargo:rerun-if-changed=locales/en.toml");
    println!("cargo:rerun-if-changed=locales/zh-CN.toml");
    println!("cargo:rerun-if-changed=locales/ja.toml");
    println!("cargo:rerun-if-changed=locales/ru.toml");
    println!("cargo:rerun-if-changed=locales/tr.toml");
    println!("cargo:rerun-if-changed=locales/uk.toml");
    println!("cargo:rerun-if-changed=locales/vi.toml");
    // EXTERNAL: Windows takes a program's icon, version details and manifest from inside the .exe.
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/rustyard.ico")
            .set_manifest_file("assets/rustyard.manifest")
            .set("ProductName", "Rustyard")
            .set("FileDescription", "Rustyard");
        if let Err(e) = res.compile() {
            println!("cargo:warning=building without an icon: {e}");
        }
    }
    if std::env::var_os("CARGO_FEATURE_GUI").is_some() {
        generate_i18n();
    }
}

fn generate_i18n() {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let locales_dir = manifest_dir.join("locales");
    let en = load_catalog(&locales_dir.join("en.toml"));
    let zh = load_translation(&locales_dir.join("zh-CN.toml"));
    let ja = load_translation(&locales_dir.join("ja.toml"));
    let ru = load_translation(&locales_dir.join("ru.toml"));
    let tr = load_translation(&locales_dir.join("tr.toml"));
    let uk = load_translation(&locales_dir.join("uk.toml"));
    let vi = load_translation(&locales_dir.join("vi.toml"));

    validate_keys(&en, &zh, "zh-CN.toml");
    validate_keys(&en, &ja, "ja.toml");
    validate_keys(&en, &ru, "ru.toml");
    validate_keys(&en, &tr, "tr.toml");
    validate_keys(&en, &uk, "uk.toml");
    validate_keys(&en, &vi, "vi.toml");

    let mut out = String::new();
    let mut missing_zh = Vec::new();
    let mut missing_ja = Vec::new();
    let mut missing_ru = Vec::new();
    let mut missing_tr = Vec::new();
    let mut missing_uk = Vec::new();
    let mut missing_vi = Vec::new();

    out.push_str("#[allow(dead_code)]\nimpl I18n {\n");
    for (key, en_val) in &en {
        if !is_valid_ident(key) {
            panic!("invalid i18n key `{key}` in en.toml");
        }
        let params = extract_placeholders(en_val, "en.toml", key);
        let en_set: BTreeSet<&str> = params.iter().map(String::as_str).collect();

        let zh_val = match zh.get(key) {
            Some(v) => {
                let zh_params = extract_placeholders(v, "zh-CN.toml", key);
                let zh_set: BTreeSet<&str> = zh_params.iter().map(String::as_str).collect();
                if zh_set != en_set {
                    panic!("placeholder mismatch for `{key}` in zh-CN.toml: expected {en_set:?}, got {zh_set:?}");
                }
                v.as_str()
            }
            None => {
                missing_zh.push(key.as_str());
                en_val.as_str()
            }
        };

        let ja_val = match ja.get(key) {
            Some(v) => {
                let ja_params = extract_placeholders(v, "ja.toml", key);
                let ja_set: BTreeSet<&str> = ja_params.iter().map(String::as_str).collect();
                if ja_set != en_set {
                    panic!("placeholder mismatch for `{key}` in ja.toml: expected {en_set:?}, got {ja_set:?}");
                }
                v.as_str()
            }
            None => {
                missing_ja.push(key.as_str());
                en_val.as_str()
            }
        };

        let ru_val = match ru.get(key) {
            Some(v) => {
                let ru_params = extract_placeholders(v, "ru.toml", key);
                let ru_set: BTreeSet<&str> = ru_params.iter().map(String::as_str).collect();
                if ru_set != en_set {
                    panic!("placeholder mismatch for `{key}` in ru.toml: expected {en_set:?}, got {ru_set:?}");
                }
                v.as_str()
            }
            None => {
                missing_ru.push(key.as_str());
                en_val.as_str()
            }
        };

        let tr_val = match tr.get(key) {
            Some(v) => {
                let tr_params = extract_placeholders(v, "tr.toml", key);
                let tr_set: BTreeSet<&str> = tr_params.iter().map(String::as_str).collect();
                if tr_set != en_set {
                    panic!("placeholder mismatch for `{key}` in tr.toml: expected {en_set:?}, got {tr_set:?}");
                }
                v.as_str()
            }
            None => {
                missing_tr.push(key.as_str());
                en_val.as_str()
            }
        };

        let uk_val = match uk.get(key) {
            Some(v) => {
                let uk_params = extract_placeholders(v, "uk.toml", key);
                let uk_set: BTreeSet<&str> = uk_params.iter().map(String::as_str).collect();
                if uk_set != en_set {
                    panic!("placeholder mismatch for `{key}` in uk.toml: expected {en_set:?}, got {uk_set:?}");
                }
                v.as_str()
            }
            None => {
                missing_uk.push(key.as_str());
                en_val.as_str()
            }
        };

        let vi_val = match vi.get(key) {
            Some(v) => {
                let vi_params = extract_placeholders(v, "vi.toml", key);
                let vi_set: BTreeSet<&str> = vi_params.iter().map(String::as_str).collect();
                if vi_set != en_set {
                    panic!("placeholder mismatch for `{key}` in vi.toml: expected {en_set:?}, got {vi_set:?}");
                }
                v.as_str()
            }
            None => {
                missing_vi.push(key.as_str());
                en_val.as_str()
            }
        };

        if params.is_empty() {
            let _ = writeln!(out, "    pub(super) fn {key}(self) -> &'static str {{");
            let _ = writeln!(out, "        match self.locale {{");
            let _ = writeln!(out, "            Locale::En => {:?},", unescape_braces(en_val));
            let _ = writeln!(out, "            Locale::ZhCn => {:?},", unescape_braces(zh_val));
            let _ = writeln!(out, "            Locale::Ja => {:?},", unescape_braces(ja_val));
            let _ = writeln!(out, "            Locale::Ru => {:?},", unescape_braces(ru_val));
            let _ = writeln!(out, "            Locale::Tr => {:?},", unescape_braces(tr_val));
            let _ = writeln!(out, "            Locale::Uk => {:?},", unescape_braces(uk_val));
            let _ = writeln!(out, "            Locale::Vi => {:?},", unescape_braces(vi_val));
            let _ = writeln!(out, "        }}");
            let _ = writeln!(out, "    }}");
        } else {
            let sig: Vec<String> = params.iter().map(|p| format!("{p}: impl std::fmt::Display")).collect();
            let _ = writeln!(out, "    pub(super) fn {key}(self, {}) -> String {{", sig.join(", "));
            let _ = writeln!(out, "        match self.locale {{");
            let _ = writeln!(out, "            Locale::En => format!({:?}),", en_val);
            let _ = writeln!(out, "            Locale::ZhCn => format!({:?}),", zh_val);
            let _ = writeln!(out, "            Locale::Ja => format!({:?}),", ja_val);
            let _ = writeln!(out, "            Locale::Ru => format!({:?}),", ru_val);
            let _ = writeln!(out, "            Locale::Tr => format!({:?}),", tr_val);
            let _ = writeln!(out, "            Locale::Uk => format!({:?}),", uk_val);
            let _ = writeln!(out, "            Locale::Vi => format!({:?}),", vi_val);
            let _ = writeln!(out, "        }}");
            let _ = writeln!(out, "    }}");
        }
    }
    out.push_str("}\n");

    report_missing("zh-CN.toml", &missing_zh);
    report_missing("ja.toml", &missing_ja);
    report_missing("ru.toml", &missing_ru);
    report_missing("tr.toml", &missing_tr);
    report_missing("uk.toml", &missing_uk);
    report_missing("vi.toml", &missing_vi);

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("i18n_catalog.rs"), out).expect("write i18n_catalog.rs");
}

fn load_catalog(path: &Path) -> BTreeMap<String, String> {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    toml::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

fn load_translation(path: &Path) -> BTreeMap<String, String> {
    let mut catalog = load_catalog(path);
    catalog.retain(|_, text| !text.trim().is_empty());
    catalog
}

fn validate_keys(en: &BTreeMap<String, String>, other: &BTreeMap<String, String>, file: &str) {
    for key in other.keys() {
        if !en.contains_key(key) {
            panic!("unknown i18n key `{key}` in {file} (missing from en.toml)");
        }
    }
}

fn is_valid_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn extract_placeholders(template: &str, file: &str, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            if chars.peek() == Some(&'{') {
                chars.next();
                continue;
            }
            let mut name = String::new();
            let mut closed = false;
            for ch in chars.by_ref() {
                if ch == '}' {
                    closed = true;
                    break;
                }
                name.push(ch);
            }
            if !closed || !is_valid_ident(&name) {
                panic!("invalid placeholder `{{{name}}}` for `{key}` in {file}");
            }
            if !out.contains(&name) {
                out.push(name);
            }
        } else if c == '}' {
            if chars.peek() == Some(&'}') {
                chars.next();
            } else {
                panic!("stray `}}` for `{key}` in {file}");
            }
        }
    }
    out
}

fn unescape_braces(template: &str) -> String {
    template.replace("{{", "{").replace("}}", "}")
}

fn report_missing(file: &str, missing: &[&str]) {
    if !missing.is_empty() {
        println!(
            "cargo:warning={file} has no text for these keys, so they show in English: {}",
            missing.join(", ")
        );
    }
}
