use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, Lit, Pat, Stmt, Token};

type Args = Punctuated<Expr, Token![,]>;
type Finding = (usize, String);

static CATALOG: LazyLock<toml::Table> =
    LazyLock::new(|| toml::from_str(include_str!("../../rustyard/locales/en.toml")).unwrap());

#[derive(Default)]
struct Desktop {
    findings: BTreeSet<Finding>,
    bindings: BTreeMap<String, Vec<Finding>>,
    modules: Vec<String>,
}

fn test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("test")
            || a.path().is_ident("cfg") && a.parse_args::<syn::Ident>().is_ok_and(|id| id == "test")
    })
}

fn has_words(text: &str) -> bool {
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' && chars.next_if_eq(&'{').is_none() {
            chars.find(|&ch| ch == '}');
        } else if c.is_alphanumeric() {
            return true;
        }
    }
    false
}

impl Desktop {
    fn check(&mut self, name: &str, args: &Args) {
        let positions: &[usize] = match name {
            "Text" | "Button" | "TextInput" | "Radio" | "text" | "span" | "button" | "text_input" | "radio"
            | "checkbox" | "label" | "placeholder" | "notify" | "setting" | "segment" | "link" | "way" | "ranked"
            | "starred" | "buttons" => &[0],
            "muted" | "faint" | "caps" | "pill" | "badge" | "small" | "wide" | "filter_button" | "star" | "warn"
            | "notice_text" | "card_heading" | "tooltip" | "Tooltip" | "action" => &[1],
            "title" => &[0, 1],
            "heading" | "empty" | "step" => &[1, 2],
            "hint" => &[2],
            _ => return,
        };
        for &position in positions {
            if let Some(expr) = args.iter().nth(position) {
                self.findings.extend(self.words(expr));
            }
        }
    }

    fn words(&self, expr: &Expr) -> Vec<Finding> {
        match expr {
            Expr::Lit(e) => match &e.lit {
                Lit::Str(s) => {
                    let value = s.value();
                    if matches!(value.as_str(), "rustyard" | "Rustyard" | "LinkedIn" | "GitHub")
                        || !value.chars().any(char::is_alphanumeric)
                    {
                        return vec![];
                    }
                    vec![(s.span().start().line, value)]
                }
                Lit::Int(n) => vec![(n.span().start().line, n.to_string())],
                Lit::Float(n) => vec![(n.span().start().line, n.to_string())],
                _ => vec![],
            },
            Expr::Path(p) => p
                .path
                .get_ident()
                .and_then(|id| self.bindings.get(&id.to_string()))
                .cloned()
                .unwrap_or_default(),
            Expr::Reference(e) => self.words(&e.expr),
            Expr::Paren(e) => self.words(&e.expr),
            Expr::Closure(e) => self.words(&e.body),
            Expr::Block(e) => self.tail(&e.block),
            Expr::Match(e) => e.arms.iter().flat_map(|arm| self.words(&arm.body)).collect(),
            Expr::If(e) => {
                let mut words = self.tail(&e.then_branch);
                if let Some((_, other)) = &e.else_branch {
                    words.extend(self.words(other));
                }
                words
            }
            Expr::MethodCall(e)
                if matches!(
                    e.method.to_string().as_str(),
                    "into" | "to_owned" | "to_string" | "as_str" | "clone"
                ) =>
            {
                self.words(&e.receiver)
            }
            Expr::Call(e) if matches!(&*e.func, Expr::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "from")) => {
                e.args.iter().flat_map(|arg| self.words(arg)).collect()
            }
            Expr::Macro(e) if e.mac.path.is_ident("format") || e.mac.path.is_ident("concat") => {
                let Ok(args) = e.mac.parse_body_with(Args::parse_terminated) else {
                    return vec![];
                };
                self.macro_words(&args, e.mac.path.is_ident("format"))
            }
            _ => vec![],
        }
    }

    fn macro_words(&self, args: &Args, formatted: bool) -> Vec<Finding> {
        let mut words = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let mut part = self.words(arg);
            if formatted && i == 0 {
                part.retain(|(_, text)| has_words(text));
            }
            words.extend(part);
        }
        words
    }

    fn tail(&self, block: &syn::Block) -> Vec<Finding> {
        match block.stmts.last() {
            Some(Stmt::Expr(expr, None)) => self.words(expr),
            _ => vec![],
        }
    }
}

impl<'ast> Visit<'ast> for Desktop {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if !test_only(&module.attrs) {
            if module.content.is_none() {
                self.modules.push(module.ident.to_string());
            } else {
                visit::visit_item_mod(self, module);
            }
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !test_only(&item.attrs) {
            visit::visit_item_fn(self, item);
        }
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        if !test_only(&item.attrs) {
            self.bindings.insert(item.ident.to_string(), self.words(&item.expr));
            visit::visit_item_const(self, item);
        }
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if !test_only(&item.attrs) {
            visit::visit_impl_item_fn(self, item);
        }
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        let outer = self.bindings.clone();
        visit::visit_block(self, block);
        self.bindings = outer;
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        visit::visit_local(self, local);
        let pat = match &local.pat {
            Pat::Type(t) => t.pat.as_ref(),
            pat => pat,
        };
        if let Pat::Ident(p) = pat {
            let words = local
                .init
                .as_ref()
                .map(|init| self.words(&init.expr))
                .unwrap_or_default();
            self.bindings.insert(p.ident.to_string(), words);
        }
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(p) = &*call.func {
            let mut path = p.path.segments.iter().rev();
            let function = path.next().unwrap();
            let widget = if function.ident == "new" {
                path.next().unwrap_or(function)
            } else {
                function
            };
            self.check(&widget.ident.to_string(), &call.args);
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let name = call.method.to_string();
        if !call.args.is_empty() && CATALOG.contains_key(&name) {
            for arg in &call.args {
                self.findings.extend(self.words(arg));
            }
        } else {
            self.check(&name, &call.args);
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if let Ok(args) = mac.parse_body_with(Args::parse_terminated) {
            if mac.path.segments.last().is_some_and(|s| s.ident == "text") {
                self.findings.extend(self.macro_words(&args, true));
            }
            for expr in &args {
                self.visit_expr(expr);
            }
        }
    }
}

fn scan(source: &str) -> Desktop {
    let mut desktop = Desktop::default();
    desktop.visit_file(&syn::parse_file(source).unwrap());
    desktop
}

fn check_module(path: &Path, report: &mut String) {
    let source = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let desktop = scan(&source);
    for (line, value) in desktop.findings {
        *report += &format!("{}:{line}: {value:?}\n", path.display());
    }
    let dir = if path.ends_with("mod.rs") {
        path.parent().unwrap().to_owned()
    } else {
        path.with_extension("")
    };
    for name in desktop.modules {
        let file = dir.join(format!("{name}.rs"));
        check_module(
            &if file.exists() {
                file
            } else {
                dir.join(name).join("mod.rs")
            },
            report,
        );
    }
}

#[test]
fn desktop_copy_uses_the_catalog() {
    let mut report = String::new();
    check_module(Path::new("../rustyard/src/gui/mod.rs"), &mut report);
    assert!(
        report.is_empty(),
        "\n{report}Use I18n with all four catalogs in crates/rustyard/locales. Pass data from the app or registry."
    );
}

#[test]
fn finds_labels_in_layouts_and_messages() {
    let source = r#"
        const SAVE: &str = "Save";
        fn view() {
            let tip: &str = if ready { "Ready" } else { t.wait() };
            column![row![button(text(SAVE)), t.text(format!("Found {n}"))],
                text_input("Search", query), checkbox(enabled).label("Auto update"),
                tooltip(icon, tip, pos), faint(t, "Credits".to_string())];
            self.notify("Could not save", true);
            text!("Page {page}");
            iced::widget::Text::new("Details");
            iced::widget::text!("{}", "Next");
        }"#;
    let found = scan(source).findings;
    let words: Vec<_> = found.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(
        words,
        [
            "Save",
            "Ready",
            "Found {n}",
            "Auto update",
            "Search",
            "Credits",
            "Could not save",
            "Page {page}",
            "Details",
            "Next"
        ]
    );
    assert!(found.contains(&(5, "Found {n}".into())));
}

#[test]
fn finds_hardcoded_values_in_catalog_calls() {
    let found = scan(
        r#"fn view() {
        let version = "1.2.3";
        t.settings_version(version);
        t.common_see_all_count(42);
        t.setup_confirm("C:/Users/Example");
    }"#,
    )
    .findings;
    assert_eq!(
        found,
        BTreeSet::from([(2, "1.2.3".into()), (4, "42".into()), (5, "C:/Users/Example".into())])
    );
}

#[test]
fn allows_catalog_text_and_non_display_arguments() {
    let source = r#"
        #[cfg(test)]
        mod tests { fn fixture() { text("Test"); } }
        #[test]
        fn sample() { button("Sample"); }
        fn view() {
            let label = t.settings_version(VERSION);
            { let label = "debug"; log(label); }
            row![button(text(label)).on_press(Message::Url("https://example.org".into())),
                text_input(t.search(), "query"), text("✓"), text("Rustyard"),
                t.text(format!("{label} →")), text(format!("{} · {n:02}", t.page())),
                text(repo.trim_start_matches("github.com/"))];
        }"#;
    assert!(scan(source).findings.is_empty());
}
