use rustyard_core::api::Coverage;
use rustyard_core::assets::Format;
use rustyard_core::config::{LanguageChoice, Locale, ThemeChoice};
use rustyard_core::console::Need;
use rustyard_core::features::{Claim, Source, State};
use rustyard_core::install::{Action, PackageJob, Plan};
use rustyard_core::manifest::{Kind, Relation};
use rustyard_core::platform::Os;
use rustyard_core::receipts::{InstalledBy, Method, Receipt, Verification};
use rustyard_core::registry::Index;
use rustyard_core::self_update::Managed;
use rustyard_core::{credits, search};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SyncStatus {
    #[default]
    Cached,
    Checking,
    Updated,
    UpToDate,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct I18n {
    locale: Locale,
}

impl I18n {
    pub(super) const fn new(locale: Locale) -> Self {
        Self { locale }
    }

    #[cfg(test)]
    pub(super) const fn en() -> Self {
        Self { locale: Locale::En }
    }

    pub(super) const fn locale(self) -> Locale {
        self.locale
    }

    pub(super) fn launch_error(self, error: &rustyard_core::Error) -> String {
        use rustyard_core::{BlockReason, LaunchTarget};
        let Some(block) = error.launch_block() else {
            return error.to_string();
        };
        let reason = match block.reason {
            BlockReason::ApplicationControl => self.launch_control(),
            BlockReason::Policy => self.launch_policy(),
            BlockReason::Signature => self.launch_signature(),
            BlockReason::Antivirus => self.launch_antivirus(),
            BlockReason::Removed => self.launch_removed(),
        };
        match &block.target {
            LaunchTarget::App(name) => self.launch_app(name, block.code, reason),
            LaunchTarget::Installer(name) => self.launch_installer(name, block.code, reason),
            LaunchTarget::Helper(name) => self.launch_helper(name, block.code, reason),
            LaunchTarget::Update if matches!(block.reason, BlockReason::Antivirus | BlockReason::Removed) => {
                self.launch_update_antivirus(block.code, reason)
            }
            LaunchTarget::Update => self.launch_update(block.code, reason),
        }
    }

    pub(super) fn ui_font(self) -> iced::Font {
        super::style::ui_font(self.locale)
    }

    pub(super) fn medium_font(self) -> iced::Font {
        super::style::medium_font(self.locale)
    }

    pub(super) fn semibold_font(self) -> iced::Font {
        super::style::semibold_font(self.locale)
    }

    pub(super) fn text<'a>(self, s: impl iced::widget::text::IntoFragment<'a>) -> iced::widget::Text<'a> {
        iced::widget::text(s).font(self.ui_font())
    }

    pub(super) fn category(self, slug: &str) -> String {
        match slug {
            "data" => self.category_data().to_string(),
            "development" => self.category_development().to_string(),
            "games" => self.category_games().to_string(),
            "productivity" => self.category_productivity().to_string(),
            "server" => self.category_server().to_string(),
            "social" => self.category_social().to_string(),
            "system" => self.category_system().to_string(),
            "terminal" => self.category_terminal().to_string(),
            other => self.capitalize(other),
        }
    }

    pub(super) fn kind(self, kind: Kind) -> &'static str {
        match kind {
            Kind::Application => self.kind_application(),
            Kind::Library => self.kind_library(),
            Kind::Framework => self.kind_framework(),
        }
    }

    pub(super) fn relation(self, rel: Relation) -> &'static str {
        match rel {
            Relation::Direct => self.relation_direct(),
            Relation::Partial => self.relation_partial(),
        }
    }

    pub(super) fn relation_meaning(self, rel: Relation) -> &'static str {
        match rel {
            Relation::Direct => self.relation_meaning_direct(),
            Relation::Partial => self.relation_meaning_partial(),
        }
    }

    pub(super) fn format_label(self, format: Format) -> &'static str {
        match format {
            Format::Zip => self.format_zip(),
            Format::TarGz => self.format_tar_gz(),
            Format::TarXz => self.format_tar_xz(),
            Format::Binary => self.format_binary(),
            Format::AppImage => self.format_appimage(),
            Format::Dmg => self.format_dmg(),
            Format::Pkg => self.format_pkg(),
            Format::Msi => self.format_msi(),
            Format::Installer => self.format_installer(),
            Format::Deb => self.format_deb(),
            Format::Rpm => self.format_rpm(),
        }
    }

    pub(super) fn method_label(self, method: &Method) -> String {
        match method {
            Method::Managed { format } => self.method_managed(self.format_label(*format)),
            Method::Assisted { format } => self.method_assisted(self.format_label(*format)),
            Method::Package { manager, package, .. } => self.method_package(manager.label(), package),
        }
    }

    pub(super) fn plan_method_label(self, plan: &Plan) -> String {
        match &plan.action {
            Action::Download { format, .. } => self.format_label(*format).to_string(),
            Action::Package { manager, .. } => manager.label().to_string(),
            Action::Build(_) => self.verification_source().to_string(),
        }
    }

    pub(super) fn verification(self, v: Verification) -> &'static str {
        match v {
            Verification::PublisherChecksum => self.verification_publisher(),
            Verification::RegistryPin => self.verification_registry(),
            Verification::GithubDigest => self.verification_github(),
            Verification::PackageManager => self.verification_package_manager(),
            Verification::SourceCommit => self.verification_source(),
            Verification::Unverified => self.verification_unverified(),
        }
    }

    pub(super) fn verification_explain(self, v: Verification) -> &'static str {
        match v {
            Verification::PublisherChecksum => self.verification_explain_publisher(),
            Verification::RegistryPin => self.verification_explain_registry(),
            Verification::GithubDigest => self.verification_explain_github(),
            Verification::PackageManager => self.verification_explain_package_manager(),
            Verification::SourceCommit => self.verification_explain_source(),
            Verification::Unverified => self.verification_explain_unverified(),
        }
    }

    pub(super) fn feature_state(self, state: State) -> &'static str {
        match state {
            State::Yes => self.feature_state_yes(),
            State::Partial => self.feature_state_partial(),
            State::Plugin => self.feature_state_plugin(),
            State::Planned => self.feature_state_planned(),
            State::No => self.feature_state_no(),
        }
    }

    pub(super) fn feature_source(self, source: Source) -> &'static str {
        match source {
            Source::Maintainer => self.feature_source_maintainer(),
            Source::Author => self.feature_source_author(),
            Source::Extracted => self.feature_source_extracted(),
            Source::Upstream => self.feature_source_upstream(),
        }
    }

    pub(super) fn claim_provenance(self, claim: &Claim) -> String {
        let source = self.feature_source(claim.source);
        match &claim.checked {
            Some(day) => {
                let shown = super::dates::day_in(self.locale, day).unwrap_or_else(|| day.clone());
                self.feature_provenance_checked(source, shown)
            }
            None => self.feature_provenance_unchecked(source),
        }
    }

    pub(super) fn claim_systems(self, claim: &Claim) -> Option<String> {
        let mut os = claim.os.clone();
        os.sort();
        os.dedup();
        if os.is_empty() || os.len() == Os::ALL.len() {
            return None;
        }
        let labels: Vec<&str> = os.iter().map(|o| o.label()).collect();
        Some(self.feature_systems_only(self.and_list(labels)))
    }

    pub(super) fn need_sentence(self, need: Need, asked: bool) -> &'static str {
        match need {
            Need::Admin if asked => self.need_admin_asked(),
            Need::Admin => self.need_admin(),
            Need::Answer => self.need_answer(),
        }
    }

    pub(super) fn theme_choice(self, choice: ThemeChoice) -> &'static str {
        match choice {
            ThemeChoice::System => self.settings_theme_system(),
            ThemeChoice::Dark => self.settings_theme_dark(),
            ThemeChoice::Light => self.settings_theme_light(),
        }
    }

    pub(super) fn language_choice(self, choice: LanguageChoice) -> &'static str {
        match choice {
            LanguageChoice::System => self.settings_lang_system(),
            LanguageChoice::En => Locale::En.native_name(),
            LanguageChoice::ZhCn => Locale::ZhCn.native_name(),
            LanguageChoice::Ja => Locale::Ja.native_name(),
            LanguageChoice::Ru => Locale::Ru.native_name(),
            LanguageChoice::Tr => Locale::Tr.native_name(),
            LanguageChoice::Uk => Locale::Uk.native_name(),
            LanguageChoice::Vi => Locale::Vi.native_name(),
        }
    }

    pub(super) fn uppercase(self, s: &str) -> String {
        match self.locale {
            Locale::Tr => s
                .chars()
                .flat_map(|c| match c {
                    'i' => 'İ'.to_uppercase(),
                    other => other.to_uppercase(),
                })
                .collect(),
            _ => s.to_uppercase(),
        }
    }

    pub(super) fn capitalize(self, s: &str) -> String {
        let mut chars = s.chars();
        match chars.next() {
            Some(first) => self.uppercase(&first.to_string()) + chars.as_str(),
            None => String::new(),
        }
    }

    pub(super) fn machine(self, os: Os) -> &'static str {
        match os {
            Os::Macos => self.machine_mac(),
            Os::Windows => self.machine_pc(),
            _ => self.machine_computer(),
        }
    }

    pub(super) fn oxidize_label(self, os: Os) -> &'static str {
        match os {
            Os::Macos => self.oxidize_label_mac(),
            Os::Windows => self.oxidize_label_pc(),
            _ => self.oxidize_label_computer(),
        }
    }

    pub(super) fn sync_status(self, status: SyncStatus) -> &'static str {
        match status {
            SyncStatus::Cached => self.sync_cached(),
            SyncStatus::Checking => self.sync_checking(),
            SyncStatus::Updated => self.sync_updated(),
            SyncStatus::UpToDate => self.sync_up_to_date(),
            SyncStatus::Offline => self.sync_offline(),
        }
    }

    pub(super) fn busy_action(self, raw: &str) -> String {
        match raw {
            "Preparing…" => self.busy_preparing().to_string(),
            "Installing…" => self.busy_installing().to_string(),
            "Updating…" => self.busy_updating().to_string(),
            "Adding…" => self.busy_adding().to_string(),
            "Restoring…" => self.busy_restoring().to_string(),
            "Replacing…" => self.busy_replacing().to_string(),
            "Removing…" => self.busy_removing().to_string(),
            "Letting go…" => self.busy_letting_go().to_string(),
            "Working" => self.common_working().to_string(),
            other => other.to_string(),
        }
    }

    pub(super) fn app_count(self, count: usize) -> String {
        match self.locale {
            Locale::Ru | Locale::Uk if !(11..=14).contains(&(count % 100)) => match count % 10 {
                1 => self.common_app_count_one(count),
                2..=4 => self.common_app_count_few(count),
                _ => self.common_app_count_many(count),
            },
            Locale::Tr => self.common_app_count_one(count),
            _ if count == 1 => self.common_app_count_one(count),
            _ => self.common_app_count_many(count),
        }
    }

    pub(super) fn sidebar_footer(self, count: usize, status: SyncStatus) -> String {
        format!("{} · {}", self.app_count(count), self.sync_status(status))
    }

    pub(super) fn credits_summary(self) -> String {
        let people: Vec<&str> = credits::PEOPLE.iter().map(|p| p.name).collect();
        self.settings_credits_summary(self.and_list(people), credits::EMPLOYER.0)
    }

    pub(super) fn featured_line(self, id: &str) -> Option<&'static str> {
        match id {
            "zed" => Some(self.apps_featured_zed()),
            "typst" => Some(self.apps_featured_typst()),
            "uv" => Some(self.apps_featured_uv()),
            _ => None,
        }
    }

    pub(super) fn may_be_the_users(self, receipt: &Receipt) -> Option<String> {
        let Method::Package {
            manager, installed_by, ..
        } = &receipt.method
        else {
            return None;
        };
        let (name, label) = (&receipt.name, manager.label());
        match installed_by {
            Some(InstalledBy::Rustyard) => None,
            Some(InstalledBy::User) => Some(self.dialog_user_installed(name, label)),
            None => Some(self.dialog_unknown_installer(name, label)),
        }
    }

    pub(super) fn decimal(self, value: f64) -> String {
        let text = format!("{value:.1}");
        if matches!(self.locale, Locale::Ru | Locale::Tr | Locale::Uk | Locale::Vi) {
            text.replace('.', ",")
        } else {
            text
        }
    }

    pub(super) fn file_size(self, bytes: u128, lower_bound: bool) -> String {
        let amount = |unit: u128| {
            let value = if lower_bound {
                (bytes / (unit / 10)) as f64 / 10.0
            } else {
                bytes as f64 / unit as f64
            };
            self.decimal(value)
        };
        match bytes {
            0..1_000 => self.library_storage_bytes(bytes),
            1_000..1_000_000 => self.library_storage_kb(amount(1_000)),
            1_000_000..1_000_000_000 => self.common_mb(amount(1_000_000)),
            _ => self.library_storage_gb(amount(1_000_000_000)),
        }
    }

    pub(super) fn plan_summary(self, plan: &Plan) -> String {
        match &plan.action {
            Action::Download {
                format,
                file_name,
                size,
                url,
                ..
            } => {
                let host = url.split('/').nth(2).unwrap_or(url);
                let mb = if *size > 0 {
                    let size = self.file_size(u128::from(*size), false);
                    match self.locale {
                        Locale::En | Locale::Ru | Locale::Tr | Locale::Uk | Locale::Vi => format!(" ({size})"),
                        Locale::ZhCn | Locale::Ja => format!("（{size}）"),
                    }
                } else {
                    String::new()
                };
                if format.is_managed() {
                    self.dialog_plan_managed(file_name, mb, host)
                } else {
                    self.dialog_plan_assisted(file_name, mb, host)
                }
            }
            Action::Package { manager, package, job } => match job {
                PackageJob::Install => self.dialog_plan_pkg_install(manager.label(), package),
                PackageJob::Update => self.dialog_plan_pkg_update(manager.label(), package),
                PackageJob::Adopt => self.dialog_plan_pkg_adopt(manager.label(), package),
            },
            Action::Build(source) => self.dialog_plan_build(source.repository(), source.short_commit()),
        }
    }

    pub(super) fn managed_sentence(self, managed: &Managed) -> String {
        match &managed.command {
            Some(command) => self.dialog_managed_update_with(managed.advice, command),
            None => managed.advice.to_string(),
        }
    }

    pub(super) fn and_list<'a>(self, items: impl IntoIterator<Item = &'a str>) -> String {
        self.join_list(items, true)
    }

    pub(super) fn or_list<'a>(self, items: impl IntoIterator<Item = &'a str>) -> String {
        self.join_list(items, false)
    }

    fn join_list<'a>(self, items: impl IntoIterator<Item = &'a str>, and: bool) -> String {
        let items: Vec<&str> = items.into_iter().collect();
        let sep = match self.locale {
            Locale::En | Locale::Ru | Locale::Tr | Locale::Uk | Locale::Vi => ", ",
            Locale::ZhCn | Locale::Ja => "、",
        };
        match items.as_slice() {
            [] => String::new(),
            [one] => (*one).to_string(),
            [rest @ .., last] if and => self.common_list_and(rest.join(sep), last),
            [rest @ .., last] => self.common_list_or(rest.join(sep), last),
        }
    }

    fn feature_names(self, index: &Index, ids: &[String], and: bool) -> String {
        let names: Vec<String> = ids.iter().map(|id| index.feature_name(id).to_string()).collect();
        let refs = names.iter().map(String::as_str);
        if and { self.and_list(refs) } else { self.or_list(refs) }
    }

    pub(super) fn coverage_note(self, index: &Index, c: &Coverage) -> String {
        let mut parts = Vec::new();
        if !c.partly.is_empty() {
            parts.push(self.needs_cov_partly(self.feature_names(index, &c.partly, true)));
        }
        if !c.lacks.is_empty() {
            parts.push(self.needs_cov_lacks(self.feature_names(index, &c.lacks, true)));
        }
        if !c.planned.is_empty() {
            parts.push(self.needs_cov_planned(self.feature_names(index, &c.planned, true)));
        }
        if !c.unknown.is_empty() {
            parts.push(self.needs_cov_unknown(self.feature_names(index, &c.unknown, true)));
        }
        let sep = match self.locale {
            Locale::En | Locale::Ru | Locale::Tr | Locale::Uk | Locale::Vi => ", ",
            Locale::ZhCn | Locale::Ja => "、",
        };
        parts.join(sep)
    }

    pub(super) fn unknown_line(
        self,
        index: &Index,
        need: &[String],
        unknown: usize,
        listed: usize,
        shown: bool,
    ) -> Option<String> {
        if unknown == 0 || need.is_empty() {
            return None;
        }
        let features = self.feature_names(index, need, false);
        let line = match (shown, unknown, listed) {
            (true, 1, _) => self.needs_unknown_shown_one(features),
            (true, n, _) => self.needs_unknown_shown_many(n, features),
            (false, 1, 0) => self.needs_unknown_hidden_one(features),
            (false, n, 0) => self.needs_unknown_hidden_many(n, features),
            (false, 1, _) => self.needs_unknown_more_one(features),
            (false, n, _) => self.needs_unknown_more_many(n, features),
        };
        Some(line)
    }

    pub(super) fn nothing_known(self, index: &Index, need: &[String], narrowed: bool) -> String {
        let features = self.feature_names(index, need, true);
        if narrowed {
            self.needs_nothing_known_narrowed(features)
        } else {
            self.needs_nothing_known(features)
        }
    }

    pub(super) fn too_many_features(self) -> String {
        self.needs_too_many(search::MOST_FEATURES)
    }
}

include!(concat!(env!("OUT_DIR"), "/i18n_catalog.rs"));

pub(super) fn detect_system_locale() -> Locale {
    if let Ok(tag) = std::env::var("RUSTYARD_LANG")
        && let Some(locale) = Locale::from_tag(&tag)
    {
        return locale;
    }
    if let Some(locale) = detect_platform_locale() {
        return locale;
    }
    if let Some(locale) = detect_env_locale() {
        return locale;
    }
    Locale::En
}

fn detect_env_locale() -> Option<Locale> {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(var)
            && !value.trim().is_empty()
            && let Some(locale) = Locale::from_tag(&value)
        {
            return Some(locale);
        }
    }
    if let Ok(value) = std::env::var("LANGUAGE") {
        for tag in value.split(':') {
            if let Some(locale) = Locale::from_tag(tag) {
                return Some(locale);
            }
        }
    }
    None
}

#[cfg(windows)]
fn detect_platform_locale() -> Option<Locale> {
    // EXTERNAL: Windows reports the user's preferred UI display languages through GetUserPreferredUILanguages.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserPreferredUILanguages(
            dw_flags: u32,
            pul_num_languages: *mut u32,
            pwsz_languages_buffer: *mut u16,
            pcch_languages_buffer: *mut u32,
        ) -> i32;
        fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }
    const MUI_LANGUAGE_NAME: u32 = 0x8;
    const LOCALE_NAME_MAX_LENGTH: usize = 85;

    let mut count = 0u32;
    let mut len = 0u32;
    // SAFETY: passing null buffer queries the required length.
    let queried = unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, std::ptr::null_mut(), &mut len) };
    if queried != 0 && len > 0 {
        let mut buf = vec![0u16; len as usize];
        // SAFETY: `buf` has space for `len` UTF-16 code units as reported by the call above.
        let ok = unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buf.as_mut_ptr(), &mut len) };
        if ok != 0 {
            let mut start = 0;
            while start < buf.len() {
                let Some(rel_end) = buf[start..].iter().position(|&c| c == 0) else {
                    break;
                };
                if rel_end == 0 {
                    break;
                }
                let tag = String::from_utf16_lossy(&buf[start..start + rel_end]);
                if let Some(locale) = Locale::from_tag(&tag) {
                    return Some(locale);
                }
                start += rel_end + 1;
            }
        }
    }

    let mut name = [0u16; LOCALE_NAME_MAX_LENGTH];
    // SAFETY: `name` holds LOCALE_NAME_MAX_LENGTH UTF-16 code units.
    let written = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), LOCALE_NAME_MAX_LENGTH as i32) };
    if written > 1 {
        let tag = String::from_utf16_lossy(&name[..(written as usize - 1)]);
        return Locale::from_tag(&tag);
    }
    None
}

#[cfg(target_os = "macos")]
fn detect_platform_locale() -> Option<Locale> {
    if let Some(locale) = detect_env_locale() {
        return Some(locale);
    }
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let cleaned = line.trim().trim_matches([',', '"', '(', ')']);
        if let Some(locale) = Locale::from_tag(cleaned) {
            return Some(locale);
        }
    }
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
fn detect_platform_locale() -> Option<Locale> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localized_counts_keep_the_number_and_agree_with_it() {
        let ru = I18n::new(Locale::Ru);
        for (count, expected) in [
            (0, "0 приложений"),
            (1, "1 приложение"),
            (2, "2 приложения"),
            (4, "4 приложения"),
            (5, "5 приложений"),
            (11, "11 приложений"),
            (12, "12 приложений"),
            (14, "14 приложений"),
            (20, "20 приложений"),
            (21, "21 приложение"),
            (22, "22 приложения"),
            (25, "25 приложений"),
            (101, "101 приложение"),
            (111, "111 приложений"),
            (112, "112 приложений"),
            (114, "114 приложений"),
        ] {
            assert_eq!(ru.app_count(count), expected);
        }
        assert_eq!(ru.and_list(["a", "b", "c"]), "a, b и c");
        assert_eq!(
            ru.apps_results_many(21, "Ёж (тест)"),
            "Найдено по запросу «Ёж (тест)» — 21"
        );
        assert_eq!(ru.common_mb(ru.decimal(2.5)), "2,5\u{a0}МБ");
        let download = rustyard_core::install::Progress::Download {
            done: 1_500_000,
            total: 3_000_000,
        };
        assert_eq!(
            super::super::progress_label_in(ru, "", Some(&download)),
            "Загрузка 1,5 из 3,0\u{a0}МБ"
        );
        assert_eq!(I18n::en().app_count(1), "1 app");
        assert_eq!(I18n::en().app_count(21), "21 apps");
        assert_eq!(I18n::new(Locale::ZhCn).app_count(2), "2 个应用");
        assert_eq!(I18n::new(Locale::Ja).app_count(21), "21 個のアプリ");
        let vi = I18n::new(Locale::Vi);
        assert_eq!(vi.app_count(1), "1 ứng dụng");
        assert_eq!(vi.app_count(21), "21 ứng dụng");
        assert_eq!(vi.and_list(["a", "b", "c"]), "a, b và c");
        assert_eq!(vi.or_list(["a", "b"]), "a hoặc b");
        assert_eq!(vi.common_mb(vi.decimal(2.5)), "2,5 MB");
        let uk = I18n::new(Locale::Uk);
        for (count, expected) in [
            (0, "0 застосунків"),
            (1, "1 застосунок"),
            (2, "2 застосунки"),
            (4, "4 застосунки"),
            (5, "5 застосунків"),
            (11, "11 застосунків"),
            (21, "21 застосунок"),
            (22, "22 застосунки"),
            (25, "25 застосунків"),
            (101, "101 застосунок"),
            (111, "111 застосунків"),
        ] {
            assert_eq!(uk.app_count(count), expected);
        }
        assert_eq!(uk.and_list(["a", "b", "c"]), "a, b та c");
        assert_eq!(
            uk.apps_results_many(21, "Кіт"),
            "Кількість результатів за запитом «Кіт» — 21"
        );
        for (count, expected) in [
            (0, "0 застосунків"),
            (1, "1 застосунок"),
            (2, "2 застосунки"),
            (4, "4 застосунки"),
            (5, "5 застосунків"),
            (11, "11 застосунків"),
            (21, "21 застосунок"),
            (22, "22 застосунки"),
            (101, "101 застосунок"),
            (111, "111 застосунків"),
        ] {
            assert!(
                uk.sidebar_footer(count, SyncStatus::Cached)
                    .starts_with(&format!("{expected} · ")),
                "wrong Ukrainian sidebar count for {count}"
            );
        }
        assert_eq!(uk.decimal(2.5), "2,5");
    }

    #[test]
    fn turkish_counts_keep_the_noun_singular() {
        let tr = I18n::new(Locale::Tr);
        assert_eq!(tr.app_count(1), "1 uygulama");
        assert_eq!(tr.app_count(2), "2 uygulama");
        assert_eq!(tr.app_count(21), "21 uygulama");
        assert_eq!(tr.and_list(["a", "b", "c"]), "a, b ve c");
        assert_eq!(
            tr.apps_results_many(21, "Işık (deneme)"),
            "“Işık (deneme)” için 21 sonuç"
        );
        assert_eq!(tr.decimal(2.5), "2,5");
        assert_eq!(tr.common_mb(tr.decimal(2.5)), "2,5 MB");
        let download = rustyard_core::install::Progress::Download {
            done: 1_500_000,
            total: 3_000_000,
        };
        assert_eq!(
            super::super::progress_label_in(tr, "", Some(&download)),
            "İndiriliyor 1,5 / 3,0 MB"
        );
    }

    #[test]
    fn turkish_uppercase_maps_dotted_and_dotless_i() {
        let tr = I18n::new(Locale::Tr);
        assert_eq!(tr.uppercase("Veri"), "VERİ");
        assert_eq!(tr.uppercase("Sistem"), "SİSTEM");
        assert_eq!(tr.uppercase("ışık"), "IŞIK");
        assert_eq!(tr.capitalize("ışık"), "Işık");
        assert_eq!(tr.capitalize("istanbul"), "İstanbul");
        assert_eq!(I18n::en().uppercase("Veri"), "VERI");
        assert_eq!(I18n::new(Locale::Ru).uppercase("установить"), "УСТАНОВИТЬ");
    }

    #[test]
    fn domain_helpers_localize_consistently() {
        let (en, zh, ja) = (I18n::new(Locale::En), I18n::new(Locale::ZhCn), I18n::new(Locale::Ja));
        assert_eq!(en.category("terminal"), "Terminal");
        assert_eq!(zh.category("terminal"), "终端");
        assert_eq!(ja.category("terminal"), "ターミナル");
        assert_eq!(zh.category("custom"), "Custom");

        assert_eq!(en.kind(Kind::Application), "Application");
        assert_eq!(zh.kind(Kind::Library), "库");
        assert_eq!(ja.kind(Kind::Framework), "フレームワーク");

        assert_eq!(en.relation(Relation::Direct), "Drop-in");
        assert_eq!(zh.relation(Relation::Partial), "近似替代");
        assert_eq!(ja.relation(Relation::Direct), "直接代替");

        assert_eq!(zh.busy_action("Installing…"), "安装中…");
        assert_eq!(ja.busy_action("Updating…"), "更新中…");
        assert_eq!(en.busy_action("Other"), "Other");

        assert_eq!(en.oxidize_label(Os::Macos), "Oxidize this Mac");
        assert_eq!(zh.oxidize_label(Os::Windows), "Rust 替代");
        assert_eq!(ja.oxidize_label(Os::Linux), "Rust 代替");
        assert_eq!(
            ja.apps_install_and_use_for(ja.common_manage(), "grep"),
            "管理して grep の代わりに使用"
        );

        assert_eq!(en.sync_status(SyncStatus::UpToDate), "up to date");
        assert_eq!(zh.sync_status(SyncStatus::Offline), "离线，使用缓存");
        assert_eq!(ja.sync_status(SyncStatus::Checking), "確認中…");

        assert_eq!(zh.language_choice(LanguageChoice::System), "跟随系统");
        assert_eq!(zh.language_choice(LanguageChoice::En), "English");
        assert_eq!(en.language_choice(LanguageChoice::ZhCn), "简体中文");
        assert_eq!(en.language_choice(LanguageChoice::Ja), "日本語");
        assert_eq!(en.language_choice(LanguageChoice::Tr), "Türkçe");
        assert_eq!(en.language_choice(LanguageChoice::Ru), "Русский");
        assert_eq!(en.language_choice(LanguageChoice::Uk), "Українська");
        assert_eq!(en.language_choice(LanguageChoice::Vi), "Tiếng Việt");
    }

    #[test]
    fn locale_fonts_use_native_cjk_families_and_weights() {
        use iced::{Font, font};
        let (en, zh, ja) = (I18n::new(Locale::En), I18n::new(Locale::ZhCn), I18n::new(Locale::Ja));
        assert_eq!(en.locale(), Locale::En);
        assert_eq!(en.ui_font(), super::super::style::UI);
        let ru = I18n::new(Locale::Ru);
        let uk = I18n::new(Locale::Uk);
        assert_eq!(ru.ui_font(), en.ui_font());
        assert_eq!(uk.ui_font(), en.ui_font());
        assert_eq!(uk.medium_font(), en.medium_font());
        assert_eq!(uk.semibold_font(), en.semibold_font());
        let vi = I18n::new(Locale::Vi);
        assert_eq!(vi.ui_font(), en.ui_font());
        assert_eq!(vi.medium_font(), en.medium_font());
        assert_eq!(vi.semibold_font(), en.semibold_font());
        assert_eq!(ru.medium_font(), en.medium_font());
        assert_eq!(ru.semibold_font(), en.semibold_font());
        let tr = I18n::new(Locale::Tr);
        assert_eq!(tr.ui_font(), en.ui_font());
        assert_eq!(tr.medium_font(), en.medium_font());
        assert_eq!(tr.semibold_font(), en.semibold_font());
        assert_eq!(en.medium_font(), super::super::style::MEDIUM);
        assert_eq!(en.semibold_font(), super::super::style::SEMIBOLD);

        #[cfg(windows)]
        {
            assert_eq!(zh.ui_font(), Font::with_name("Microsoft YaHei UI"));
            assert_eq!(zh.medium_font().weight, font::Weight::Normal);
            assert_eq!(zh.semibold_font().weight, font::Weight::Bold);
            assert_eq!(ja.ui_font(), Font::with_name("Yu Gothic UI"));
            assert_eq!(ja.medium_font().weight, font::Weight::Normal);
            assert_eq!(ja.semibold_font().weight, font::Weight::Bold);
        }
        #[cfg(target_os = "macos")]
        {
            assert_eq!(zh.ui_font(), Font::with_name("PingFang SC"));
            assert_eq!(zh.medium_font().weight, font::Weight::Medium);
            assert_eq!(zh.semibold_font().weight, font::Weight::Semibold);
            assert_eq!(ja.ui_font(), Font::with_name("Hiragino Sans"));
            assert_eq!(ja.medium_font().weight, font::Weight::Medium);
            assert_eq!(ja.semibold_font().weight, font::Weight::Semibold);
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            assert_eq!(zh.ui_font(), Font::with_name("Noto Sans CJK SC"));
            assert_eq!(zh.medium_font().weight, font::Weight::Normal);
            assert_eq!(zh.semibold_font().weight, font::Weight::Bold);
            assert_eq!(ja.ui_font(), Font::with_name("Noto Sans CJK JP"));
            assert_eq!(ja.medium_font().weight, font::Weight::Normal);
            assert_eq!(ja.semibold_font().weight, font::Weight::Bold);
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn localized_text_shapes_without_missing_glyphs() {
        use iced::advanced::text::{Alignment, Paragraph, Renderer, Text};
        {
            let mut fonts = iced::advanced::graphics::text::font_system().write().unwrap();
            for font in super::super::style::FONTS {
                fonts.load_font(font.into());
            }
        }
        let cases = [
            (
                I18n::new(Locale::Ru),
                [
                    "Ёж и ёлка",
                    "Установить",
                    "Русский",
                    "Обзор",
                    "22 приложения",
                    "Мои приложения",
                    "1,5\u{a0}МБ",
                ],
            ),
            (
                I18n::new(Locale::Tr),
                [
                    "Türkçe",
                    "Kur",
                    "Kaldır",
                    "Güncelle",
                    "Yıldız",
                    "Otomatik güncelle",
                    "Veri · Sistem · ışık · 29 Aralık 2026",
                ],
            ),
            (
                I18n::new(Locale::Uk),
                [
                    "Українська",
                    "Установити",
                    "Налаштування",
                    "Огляд",
                    "22 застосунки",
                    "Мої застосунки",
                    "1,5\u{a0}МБ",
                ],
            ),
            (
                I18n::new(Locale::ZhCn),
                [
                    "系统",
                    "热门",
                    "最近更新",
                    "Rust 替代",
                    "92 个应用",
                    "简体中文 · 发现 · 浏览 · 设置 · 我的应用",
                    "★ ✓ → · – … × “” 「」 （）",
                ],
            ),
            (
                I18n::new(Locale::Ja),
                [
                    "システム",
                    "人気順",
                    "更新順",
                    "Rust 代替",
                    "92 個のアプリ",
                    "日本語 · 見つける · ブラウズ · 設定 · マイアプリ",
                    "★ ✓ → · – … × “” 「」 （）",
                ],
            ),
        ];
        for (t, samples) in cases {
            for sample in samples {
                for font in [t.ui_font(), t.medium_font(), t.semibold_font()] {
                    let p = <iced::Renderer as Renderer>::Paragraph::with_text(Text {
                        content: sample,
                        bounds: iced::Size::new(1000.0, 200.0),
                        size: 16.0.into(),
                        line_height: iced::widget::text::LineHeight::default(),
                        font,
                        align_x: Alignment::Default,
                        align_y: iced::alignment::Vertical::Top,
                        shaping: iced::widget::text::Shaping::default(),
                        wrapping: iced::widget::text::Wrapping::None,
                    });
                    let mut total = 0usize;
                    let mut missing = Vec::new();
                    for run in p.buffer().layout_runs() {
                        for g in run.glyphs {
                            total += 1;
                            if g.glyph_id == 0 {
                                missing.push(&sample[g.start..g.end]);
                            }
                        }
                    }
                    assert!(total > 0, "{sample}");
                    assert!(
                        missing.is_empty(),
                        "missing glyphs for {font:?} in {sample}: {missing:?}"
                    );
                }
            }
        }
        let ja = I18n::new(Locale::Ja);
        let install = <iced::Renderer as Renderer>::Paragraph::with_text(Text {
            content: ja.common_install(),
            bounds: iced::Size::new(80.0, 200.0),
            size: 13.0.into(),
            line_height: iced::widget::text::LineHeight::default(),
            font: ja.medium_font(),
            align_x: Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: iced::widget::text::Shaping::default(),
            wrapping: iced::widget::text::Wrapping::WordOrGlyph,
        });
        assert_eq!(
            install.buffer().layout_runs().count(),
            1,
            "Japanese install button label wrapped: {}",
            ja.common_install()
        );
    }
}
