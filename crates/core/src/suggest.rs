//! Draft claims about what an application can do, read from its README and
//! its GitHub topics without any model. A sentence that names a feature, in
//! the words search reads, becomes a draft whose quote is that sentence as a
//! reader sees it. Drafts are only ever `yes` or `planned`: `no`, `partial`
//! and `plugin` need a person, and so does every draft before it is kept.

use crate::features::{Claim, Feature, Source, State, TEXT_MAX, Vocabulary, is_plain};
use crate::search::{NEGATIONS, words_of};

/// A claim drafted from the project's own words, with where it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub claim: Claim,
    /// The headings above the sentence, outermost first. Empty for a
    /// sentence before any heading and for a topic.
    pub headings: Vec<String>,
}

/// What is known about one application to draft claims from.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    pub category: Option<&'a str>,
    /// `https://github.com/<owner>/<repo>`.
    pub repository: &'a str,
    /// A permalink to the README at one commit, and its text.
    pub readme: Option<(&'a str, &'a str)>,
    pub topics: &'a [String],
    /// Features that already have a claim, which get no draft.
    pub claimed: &'a [String],
}

/// Drafts a claim for each feature the README or the topics name, at most
/// one per feature, in the order of `features`. README sentences come before
/// topics.
pub fn suggest(features: &[Feature], app: &Sources) -> Vec<Suggestion> {
    let vocabulary = Vocabulary::new(features);
    let wanted = |f: &Feature, found: &[Suggestion]| {
        f.applies_to_category(app.category)
            && !app.claimed.contains(&f.id)
            && !found.iter().any(|s| s.claim.feature == f.id)
    };
    let mut found: Vec<Suggestion> = Vec::new();
    if let Some((evidence, text)) = app.readme {
        let page = Page::new(text);
        for block in blocks(text) {
            for sentence in sentences(&block.text) {
                for (feature, state) in mentions(&vocabulary, &block, sentence) {
                    if wanted(feature, &found) && is_quotable(sentence, &page) {
                        found.push(Suggestion {
                            claim: draft(&feature.id, state, Source::Extracted, evidence, sentence),
                            headings: block.headings.clone(),
                        });
                    }
                }
            }
        }
    }
    for topic in app.topics {
        if let Some(feature) = vocabulary.get(&topic.replace('-', " "))
            && wanted(feature, &found)
            && !is_loose(topic)
        {
            found.push(Suggestion {
                claim: draft(&feature.id, State::Yes, Source::Upstream, app.repository, topic),
                headings: Vec::new(),
            });
        }
    }
    found.sort_by_key(|s| features.iter().position(|f| f.id == s.claim.feature));
    found
}

fn draft(feature: &str, state: State, source: Source, evidence: &str, quote: &str) -> Claim {
    Claim {
        feature: feature.to_string(),
        state,
        source,
        evidence: evidence.to_string(),
        quote: Some(quote.to_string()),
        checked: None,
        note: None,
        os: Vec::new(),
    }
}

fn is_quotable(sentence: &str, page: &Page) -> bool {
    is_plain(sentence, TEXT_MAX) && page.has(sentence)
}

/// A link to a file in a GitHub repository at one commit.
pub fn permalink(owner: &str, repo: &str, sha: &str, path: &str) -> String {
    format!("https://github.com/{owner}/{repo}/blob/{sha}/{path}")
}

/// Where to fetch the text of an evidence page: a file on GitHub as it is
/// stored, any other page as it is served, without the fragment.
pub fn raw_url(evidence: &str) -> String {
    let page = evidence.split('#').next().unwrap_or_default();
    let Some(rest) = page.strip_prefix("https://github.com/") else {
        return page.to_string();
    };
    let parts: Vec<&str> = rest.splitn(5, '/').collect();
    match parts.as_slice() {
        [owner, repo, "blob", commit, path] if !path.is_empty() => {
            format!("https://raw.githubusercontent.com/{owner}/{repo}/{commit}/{path}")
        }
        _ => page.to_string(),
    }
}

/// Whether `quote` is on `page`, word for word, comparing the page as it is
/// stored and as a reader sees it (see [`readable`]), with whitespace
/// collapsed in all three.
pub fn quote_on_page(quote: &str, page: &str) -> bool {
    Page::new(page).has(quote)
}

/// A page read once, for checking many quotes.
struct Page {
    stored: String,
    seen: String,
}

impl Page {
    fn new(text: &str) -> Self {
        Page {
            stored: squash(text),
            seen: squash(&readable(text)),
        }
    }

    fn has(&self, quote: &str) -> bool {
        let quote = squash(quote);
        !quote.is_empty() && (self.stored.contains(&quote) || self.seen.contains(&quote))
    }
}

/// Runs of whitespace as one space, and none at either end.
pub fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of a Markdown or HTML page as a reader sees it, one source line
/// per line: no tags (nor scripts and styles), entities decoded, links as
/// their text, and no emphasis marks, code ticks, heading hashes, list
/// markers, task boxes or table pipes.
pub fn readable(page: &str) -> String {
    let text = without_escapes(&without_markup(page));
    let text = text.replace("**", "").replace("__", "").replace('`', "");
    let lines: Vec<String> = text.lines().map(without_line_marks).collect();
    without_emphasis(&lines.join("\n"))
}

/// The page with tags, entities and link targets gone, lines kept.
fn without_markup(page: &str) -> String {
    let text = if looks_like_html(page) {
        unescape(&html_text(page))
    } else {
        page.to_string()
    };
    without_links(&unescape(&without_tags(&text)))
}

fn looks_like_html(page: &str) -> bool {
    let start: String = page.chars().take(2000).collect::<String>().to_lowercase();
    start.contains("<html") || start.contains("<!doctype html")
}

/// The text of an HTML document: every tag as a space, comments and
/// declarations gone, nothing from inside `script` and `style`.
fn html_text(page: &str) -> String {
    let mut out = String::with_capacity(page.len());
    let mut rest = page;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let after = &rest[1..];
        if let Some(comment) = after.strip_prefix("!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
        } else if after.starts_with(['!', '?']) {
            rest = after.find('>').map_or("", |end| &after[end + 1..]);
        } else if let Some(name) = tag_name(after) {
            let end = tag_end(after).map_or(after.len(), |e| e + 1);
            let closing = after.starts_with('/');
            let self_closing = after[..end].trim_end_matches('>').ends_with('/');
            rest = &after[end..];
            out.push(' ');
            if !closing && !self_closing && matches!(name.as_str(), "script" | "style") {
                rest = skip_raw_text(rest, &name);
                out.push(' ');
            }
        } else {
            out.push('<');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The lowercase name of the tag `text` starts (after its `<`), if it is one.
fn tag_name(text: &str) -> Option<String> {
    let text = text.strip_prefix('/').unwrap_or(text);
    if !text.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == ':'))
        .unwrap_or(text.len());
    Some(text[..end].to_ascii_lowercase())
}

/// Where the tag ends: the first `>` outside a quoted attribute value.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

/// What follows the end tag of `name`, which ends a script or style.
fn skip_raw_text<'t>(text: &'t str, name: &str) -> &'t str {
    let lower = text.to_ascii_lowercase();
    let Some(at) = lower.find(&format!("</{name}")) else {
        return "";
    };
    let after = &text[at..];
    after.find('>').map_or("", |end| &after[end + 1..])
}

/// Every `<...>` as a space, as a Markdown page shows inline HTML.
fn without_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        match after.find('>') {
            Some(end) if end > 0 => {
                out.push(' ');
                rest = &after[end + 1..];
            }
            _ => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The named entities pages use most.
const ENTITIES: [(&str, &str); 40] = [
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{a0}"),
    ("ensp", "\u{2002}"),
    ("emsp", "\u{2003}"),
    ("thinsp", "\u{2009}"),
    ("zwj", "\u{200d}"),
    ("zwnj", "\u{200c}"),
    ("shy", "\u{ad}"),
    ("ndash", "\u{2013}"),
    ("mdash", "\u{2014}"),
    ("hellip", "\u{2026}"),
    ("lsquo", "\u{2018}"),
    ("rsquo", "\u{2019}"),
    ("sbquo", "\u{201a}"),
    ("ldquo", "\u{201c}"),
    ("rdquo", "\u{201d}"),
    ("bdquo", "\u{201e}"),
    ("laquo", "\u{ab}"),
    ("raquo", "\u{bb}"),
    ("copy", "\u{a9}"),
    ("reg", "\u{ae}"),
    ("trade", "\u{2122}"),
    ("middot", "\u{b7}"),
    ("bull", "\u{2022}"),
    ("rarr", "\u{2192}"),
    ("larr", "\u{2190}"),
    ("uarr", "\u{2191}"),
    ("darr", "\u{2193}"),
    ("harr", "\u{2194}"),
    ("times", "\u{d7}"),
    ("divide", "\u{f7}"),
    ("deg", "\u{b0}"),
    ("plusmn", "\u{b1}"),
    ("sect", "\u{a7}"),
    ("para", "\u{b6}"),
    ("euro", "\u{20ac}"),
];

/// Entities as the characters they stand for: numeric ones and the named
/// ones in [`ENTITIES`]. Others stay as written.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        match entity(rest) {
            Some((decoded, used)) => {
                out.push_str(&decoded);
                rest = &rest[used..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// The entity at the start of `text` (after its `&`), and how many bytes it
/// takes.
fn entity(text: &str) -> Option<(String, usize)> {
    if let Some(number) = text.strip_prefix('#') {
        let (digits, radix, skip) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16, 2),
            None => (number, 10, 1),
        };
        let len = digits.find(|c: char| !c.is_digit(radix)).unwrap_or(digits.len());
        if len == 0 {
            return None;
        }
        let code = u32::from_str_radix(&digits[..len], radix).ok();
        let c = code
            .and_then(char::from_u32)
            .filter(|c| *c != '\0')
            .unwrap_or('\u{fffd}');
        let semicolon = usize::from(digits[len..].starts_with(';'));
        return Some((c.to_string(), skip + len + semicolon));
    }
    let end = text.find(';')?;
    let name = &text[..end];
    ENTITIES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| (c.to_string(), end + 1))
}

/// Markdown links and images as their text, also when one holds another,
/// as a badge in a link does.
fn without_links(text: &str) -> String {
    let mut text = text.to_string();
    loop {
        let next = links_as_text(&text);
        if next == text {
            return text;
        }
        text = next;
    }
}

/// `[text](target)`, `![text](target)` and `[text][ref]` as their text, once.
fn links_as_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        let (before, from) = rest.split_at(at);
        let image = before.ends_with('!');
        match link(&from[1..]) {
            Some((label, used)) => {
                out.push_str(if image { &before[..before.len() - 1] } else { before });
                out.push_str(label);
                rest = &from[1 + used..];
            }
            None => {
                out.push_str(before);
                out.push('[');
                rest = &from[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text of the link `text` starts (after its `[`), and how many bytes
/// the link takes.
fn link(text: &str) -> Option<(&str, usize)> {
    let close = text.find(']')?;
    let label = &text[..close];
    let after = &text[close + 1..];
    let (open, end) = match after.chars().next()? {
        '(' => ('(', ')'),
        '[' => ('[', ']'),
        _ => return None,
    };
    let target = after.strip_prefix(open)?;
    let len = target.find(end)?;
    Some((label, close + 1 + 1 + len + 1))
}

/// A line without the marks that only shape it: heading hashes, list
/// markers, task boxes and table pipes.
fn without_line_marks(line: &str) -> String {
    let line = without_line_break(line);
    if let Some((_, title)) = atx_heading(line) {
        return title.to_string();
    }
    if let Some((text, _)) = list_item(line, false) {
        return text.to_string();
    }
    if let Some(cells) = table_row(line) {
        return cells;
    }
    line.to_string()
}

/// A line without the backslash that ends it to break the line there.
fn without_line_break(line: &str) -> &str {
    line.strip_suffix('\\').unwrap_or(line)
}

/// `# Title` up to `###### Title`, indented at most three spaces: the level
/// and the title.
fn atx_heading(line: &str) -> Option<(usize, &str)> {
    let indent = line.len() - line.trim_start().len();
    if indent > 3 {
        return None;
    }
    let text = line.trim_start();
    let level = text.chars().take_while(|c| *c == '#').count();
    let title = &text[level..];
    let spaced = title.starts_with(char::is_whitespace) || title.is_empty();
    ((1..=6).contains(&level) && spaced).then(|| (level, title.trim()))
}

/// A list item's text, and for a task its box: `Some(true)` when checked.
/// With `ordered`, numbered items count too.
fn list_item(line: &str, ordered: bool) -> Option<(&str, Option<bool>)> {
    let text = line.trim_start();
    let marker = if text.starts_with(['-', '*', '+']) {
        1
    } else if ordered {
        let digits = text.chars().take_while(char::is_ascii_digit).count();
        let numbered = (1..=9).contains(&digits) && text[digits..].starts_with(['.', ')']);
        if !numbered {
            return None;
        }
        digits + 1
    } else {
        return None;
    };
    let rest = &text[marker..];
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    for (mark, done) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
        if let Some(task) = rest.strip_prefix(mark)
            && task.starts_with(char::is_whitespace)
        {
            return Some((task.trim_start(), Some(done)));
        }
    }
    Some((rest, None))
}

/// A table row's cells, separated by spaces; nothing for the row under the
/// header.
fn table_row(line: &str) -> Option<String> {
    let row = line.trim();
    if !row.starts_with('|') {
        return None;
    }
    if row.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
        return Some(String::new());
    }
    Some(row.replace('|', " "))
}

/// Backslash escapes outside code as the characters they keep: `\_` as
/// `_`.
fn without_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut code = false;
    while let Some(c) = chars.next() {
        code ^= c == '`';
        match chars.peek() {
            Some(next) if c == '\\' && !code && next.is_ascii_punctuation() => {}
            _ => out.push(c),
        }
    }
    out
}

/// Without `*` and `_` used for emphasis: one that starts a word or ends
/// one. Inside words (`snake_case`) they stay.
fn without_emphasis(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    let solid = |c: Option<&char>| c.is_some_and(|c| !c.is_whitespace());
    chars
        .iter()
        .enumerate()
        .filter(|&(i, &c)| {
            let before = i.checked_sub(1).and_then(|b| chars.get(b));
            let after = chars.get(i + 1);
            let mark = matches!(c, '*' | '_');
            !(mark && ((!word(before) && solid(after)) || (solid(before) && !word(after))))
        })
        .map(|(_, c)| c)
        .collect()
}

/// The text of one heading, paragraph or list item, and the headings it is
/// under.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Block {
    text: String,
    headings: Vec<String>,
    /// For a list item, the paragraph that ends in a colon right above its
    /// list: "The biggest gaps today:".
    lead: Option<String>,
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Heading,
    Paragraph,
    Item(Option<bool>),
}

/// The headings, paragraphs and list items of a page, as readers see them.
/// Code blocks and tables are left out: they are not sentences.
fn blocks(page: &str) -> Vec<Block> {
    let mut reader = Blocks::default();
    for line in without_markup(page).lines() {
        reader.line(line);
    }
    reader.flush();
    reader.done
}

#[derive(Default)]
struct Blocks {
    done: Vec<Block>,
    headings: Vec<(usize, String)>,
    lines: Vec<String>,
    kind: Option<Kind>,
    fence: Option<String>,
    lead: Option<String>,
}

impl Blocks {
    fn line(&mut self, line: &str) {
        let trimmed = line.trim();
        if let Some(fence) = &self.fence {
            if trimmed.starts_with(fence.as_str()) {
                self.fence = None;
            }
            return;
        }
        if let Some(fence) = fence(trimmed) {
            self.flush();
            self.fence = Some(fence);
        } else if trimmed.is_empty() || table_row(line).is_some() {
            self.flush();
        } else if let Some((level, title)) = atx_heading(line) {
            self.flush();
            self.heading(level, title.trim_end_matches('#'));
        } else if let Some(level) = setext_level(trimmed) {
            match (self.kind, self.lines.as_slice()) {
                (Some(Kind::Paragraph), [title]) => {
                    let title = title.clone();
                    self.lines.clear();
                    self.kind = None;
                    self.heading(level, &title);
                }
                _ => self.flush(),
            }
        } else if let Some((text, task)) = list_item(line, true) {
            self.flush();
            self.kind = Some(Kind::Item(task));
            self.lines.push(text.to_string());
        } else if self.kind.is_some() || !line.starts_with("    ") {
            self.kind.get_or_insert(Kind::Paragraph);
            self.lines.push(without_line_break(trimmed).to_string());
        }
    }

    fn heading(&mut self, level: usize, title: &str) {
        self.headings.retain(|(l, _)| *l < level);
        let title = inline(title);
        self.headings.push((level, title.clone()));
        self.push(Kind::Heading, title);
    }

    fn flush(&mut self) {
        if let Some(kind) = self.kind.take() {
            let text = inline(&self.lines.join(" "));
            self.push(kind, text);
        }
        self.lines.clear();
    }

    fn push(&mut self, kind: Kind, text: String) {
        if text.is_empty() {
            return;
        }
        let item = matches!(kind, Kind::Item(_));
        if !item {
            self.lead = None;
        }
        self.done.push(Block {
            text: text.clone(),
            headings: self.headings.iter().map(|(_, h)| h.clone()).collect(),
            lead: if item { self.lead.clone() } else { None },
            kind,
        });
        if kind == Kind::Paragraph && text.ends_with(':') {
            self.lead = Some(text);
        }
    }
}

/// The fence a fenced code block starts with: three or more backticks or
/// tildes.
fn fence(line: &str) -> Option<String> {
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let len = line.chars().take_while(|c| *c == mark).count();
    (len >= 3).then(|| mark.to_string().repeat(len))
}

/// The level of the heading a line of `=` (1) or `-` (2) underlines.
fn setext_level(line: &str) -> Option<usize> {
    let mark = line.chars().next()?;
    let all = line.chars().all(|c| c == mark);
    match mark {
        '=' if all => Some(1),
        '-' if all && line.len() >= 2 => Some(2),
        _ => None,
    }
}

/// Inline text as a reader sees it, on one line. An emphasis mark left
/// alone where a tag was, as in `*made in <a>Rust</a>*`, goes too.
fn inline(text: &str) -> String {
    let text = without_escapes(text);
    let text = without_emphasis(&text.replace("**", "").replace("__", "").replace('`', ""));
    text.split_whitespace()
        .filter(|w| !w.chars().all(|c| matches!(c, '*' | '_')))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The sentences of a text: it splits after `.`, `!` or `?` and a space,
/// unless what follows starts in lowercase or what ends is an abbreviation.
fn sentences(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (k, (at, c)) in chars.iter().enumerate() {
        let ends = matches!(c, '.' | '!' | '?')
            && chars.get(k + 1).is_some_and(|(_, n)| *n == ' ')
            && chars.get(k + 2).is_some_and(|(_, n)| !n.is_lowercase())
            && !abbreviation(&text[start..*at]);
        if ends {
            found.push(text[start..=*at].trim());
            start = at + 1;
        }
    }
    found.push(text[start..].trim());
    found.retain(|s| !s.is_empty());
    found
}

fn abbreviation(before: &str) -> bool {
    let word = before.rsplit(' ').next().unwrap_or_default().to_lowercase();
    matches!(
        word.as_str(),
        "e.g" | "i.e" | "etc" | "vs" | "cf" | "approx" | "incl" | "no"
    ) || word.chars().count() == 1
}

/// How many words after a feature's name a negation still applies to it:
/// "tabs are not supported". Before the name, it applies to the whole
/// sentence: "no tabs, splits or themes".
const NEGATION_REACH_AFTER: usize = 3;

/// Words that say a feature is missing, besides search's own negations.
const MORE_NEGATIONS: [&str; 7] = ["lacks", "lack", "lacking", "unlike", "never", "cannot", "nor"];

/// Verbs that say a feature is missing when "t" follows: words are split at
/// the apostrophe, so "doesn't" reads as "doesn" and "t".
const NEGATED_VERBS: [&str; 10] = [
    "doesn", "don", "isn", "won", "aren", "can", "didn", "hasn", "haven", "wasn",
];

/// Words in a heading that say what is under it is not what the app does
/// now: its limits, other projects, steps to follow, or how to install,
/// build or fund it.
const NOT_FEATURES: [&[&str]; 65] = [
    &["gaps"],
    &["missing"],
    &["pro"],
    &["enterprise"],
    &["get", "started"],
    &["policy"],
    &["architecture"],
    &["other", "tools"],
    &["other", "programs"],
    &["other", "projects"],
    &["sister", "projects"],
    &["editor", "support"],
    &["promotion"],
    &["quickstart"],
    &["quick", "start"],
    &["getting", "started"],
    &["usage"],
    &["how", "to", "use"],
    &["examples"],
    &["limitation"],
    &["limitations"],
    &["non", "goal"],
    &["non", "goals"],
    &["nongoals"],
    &["known", "issue"],
    &["known", "issues"],
    &["known", "bugs"],
    &["caveats"],
    &["comparison"],
    &["comparisons"],
    &["compared"],
    &["alternative"],
    &["alternatives"],
    &["vs"],
    &["versus"],
    &["similar"],
    &["related"],
    &["inspiration"],
    &["inspired"],
    &["install"],
    &["installation"],
    &["installing"],
    &["uninstall"],
    &["uninstalling"],
    &["from", "source"],
    &["building"],
    &["prerequisites"],
    &["requirements"],
    &["contributing"],
    &["contributors"],
    &["license"],
    &["licence"],
    &["licensing"],
    &["credits"],
    &["acknowledgements"],
    &["acknowledgments"],
    &["thanks"],
    &["sponsors"],
    &["sponsor"],
    &["donate"],
    &["faq"],
    &["troubleshooting"],
    &["testimonials"],
    &["changelog"],
    &["star", "history"],
];

/// Headings that, as the whole heading, are about working on the project
/// rather than using it.
const NOT_FEATURE_HEADINGS: [&str; 10] = [
    "build",
    "development",
    "developing",
    "hacking",
    "testing",
    "tests",
    "documentation",
    "docs",
    "links",
    "community",
];

/// Words that say a feature is still to come.
const PLANNED: [&[&str]; 6] = [
    &["planned"],
    &["roadmap"],
    &["todo"],
    &["coming", "soon"],
    &["not", "yet"],
    &["work", "in", "progress"],
];

/// The features a sentence says the app has or plans, with their state.
fn mentions<'f>(vocabulary: &Vocabulary<'f>, block: &Block, sentence: &str) -> Vec<(&'f Feature, State)> {
    let heading_words: Vec<String> = block.headings.iter().flat_map(|h| words_of(h)).collect();
    let off_topic = NOT_FEATURES.iter().any(|p| contains(&heading_words, p))
        || block
            .headings
            .iter()
            .any(|h| NOT_FEATURE_HEADINGS.contains(&h.to_lowercase().as_str()));
    let lead: Vec<String> = block.lead.iter().flat_map(|l| words_of(l)).collect();
    let lead_off_topic = NOT_FEATURES.iter().any(|p| contains(&lead, p));
    if off_topic || lead_off_topic || sentence.ends_with('?') {
        return Vec::new();
    }
    let words: Vec<String> = words_of(&prose(sentence)).collect();
    let state = match block.kind {
        Kind::Item(Some(true)) => State::Yes,
        Kind::Item(Some(false)) => State::Planned,
        _ if says_planned(&heading_words) && contains_any(&heading_words, &["feature", "features"]) => {
            return Vec::new();
        }
        _ if says_planned(&heading_words) || says_planned(&lead) || says_planned(&words) => State::Planned,
        _ => State::Yes,
    };
    let mut found = Vec::new();
    let mut i = 0;
    while i < words.len() {
        match vocabulary.at(&words, i) {
            Some((feature, n)) if named_exactly(feature, &words[i..i + n]) => {
                if !negated(&words, i, i + n) && !names_a_file_type(&words, i + n) {
                    found.push((feature, state));
                }
                i += n;
            }
            _ => i += 1,
        }
    }
    found
}

/// Names and aliases that find the right apps in a query but in a README
/// more often mean something else: "for AI agents", "GPU compute", "the n
/// and N keybindings", "ribbon tabs". They suggest nothing on their own.
const LOOSE_TERMS: [&str; 6] = ["ai", "ai agent", "gpu", "keybindings", "keyboard shortcuts", "tabs"];

/// Whether `words` are the feature's name or one of its aliases, word for
/// word, or their plural. Search also reads a word as its stem, a plural as
/// its singular and words run together ("script" as "scripting",
/// "embedding" as "embeddings", "it's so" as "sso"), which is right for a
/// query but too loose for a claim.
fn named_exactly(feature: &Feature, words: &[String]) -> bool {
    let terms = std::iter::once(&feature.name).chain(&feature.aliases);
    terms
        .filter(|t| !is_loose(t))
        .any(|term| same_words(&words_of(term).collect::<Vec<_>>(), words))
}

fn is_loose(term: &str) -> bool {
    let words: Vec<String> = words_of(term).collect();
    LOOSE_TERMS
        .iter()
        .any(|loose| same_words(&words_of(loose).collect::<Vec<_>>(), &words))
}

/// Whether `words` are `term`, word for word, or its plural.
fn same_words(term: &[String], words: &[String]) -> bool {
    term.len() == words.len()
        && term
            .iter()
            .zip(words)
            .all(|(t, w)| t == w || w.strip_suffix('s') == Some(t.as_str()))
}

/// "Markdown files" and "PDF files" are files the app reads, not features.
fn names_a_file_type(words: &[String], end: usize) -> bool {
    words.get(end).is_some_and(|w| w == "file" || w == "files")
}

fn says_planned(words: &[String]) -> bool {
    PLANNED.iter().any(|p| contains(words, p))
}

fn contains_any(words: &[String], any: &[&str]) -> bool {
    words.iter().any(|w| any.contains(&w.as_str()))
}

fn contains(words: &[String], phrase: &[&str]) -> bool {
    words
        .windows(phrase.len())
        .any(|w| w.iter().zip(phrase).all(|(a, b)| a == b))
}

/// Whether a negation comes before the words `start..end` in the sentence,
/// or shortly after them. "Not yet" says planned, not missing.
fn negated(words: &[String], start: usize, end: usize) -> bool {
    let after = end..words.len().min(end + NEGATION_REACH_AFTER);
    (0..start).chain(after).any(|k| is_negation(words, k))
}

fn is_negation(words: &[String], k: usize) -> bool {
    let w = words[k].as_str();
    let next = words.get(k + 1).map(String::as_str);
    if w == "not" && next == Some("yet") {
        return false;
    }
    NEGATIONS.contains(&w) || MORE_NEGATIONS.contains(&w) || (NEGATED_VERBS.contains(&w) && next == Some("t"))
}

/// A sentence without what names code rather than says something: web
/// addresses, paths, file names, flags and identifiers such as `Bun.sql`.
fn prose(sentence: &str) -> String {
    sentence
        .split(' ')
        .filter(|w| !is_code(w.trim_end_matches(['.', ',', ':', ';', ')', '!', '?'])))
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_code(word: &str) -> bool {
    let inner_dot = word
        .char_indices()
        .any(|(i, c)| c == '.' && i > 0 && word[i + 1..].starts_with(|n: char| n.is_alphanumeric()));
    inner_dot || word.starts_with("--") || word.contains(['/', '\\', '=', '@', '$', '~', '_'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn features() -> Vec<Feature> {
        let text = r#"
[[feature]]
id = "gpu-rendering"
name = "GPU rendering"
aliases = ["gpu", "gpu accelerated"]

[[feature]]
id = "tabs"
name = "Tabs"
aliases = ["tabbed", "tab bar", "multiple tabs"]

[[feature]]
id = "splits"
name = "Split panes"
aliases = ["panes", "split view"]

[[feature]]
id = "ligatures"
name = "Font ligatures"
aliases = ["ligature"]
applies_to = ["development", "terminal"]

[[feature]]
id = "themes"
name = "Themes"
aliases = ["theme", "dark mode"]

[[feature]]
id = "ai-assistant"
name = "AI assistant"
aliases = ["ai", "ai agent"]

[[feature]]
id = "sync"
name = "Sync between devices"
aliases = ["syncing", "cloud sync"]
"#;
        crate::features::parse_features(text, &[]).unwrap()
    }

    const EVIDENCE: &str = "https://github.com/o/r/blob/0123abc/README.md";

    fn run(readme: &str, category: &str, topics: &[&str], claimed: &[&str]) -> Vec<(String, State, String)> {
        let topics: Vec<String> = topics.iter().map(|t| t.to_string()).collect();
        let claimed: Vec<String> = claimed.iter().map(|t| t.to_string()).collect();
        let sources = Sources {
            category: Some(category),
            repository: "https://github.com/o/r",
            readme: Some((EVIDENCE, readme)),
            topics: &topics,
            claimed: &claimed,
        };
        suggest(&features(), &sources)
            .into_iter()
            .map(|s| (s.claim.feature, s.claim.state, s.claim.quote.unwrap()))
            .collect()
    }

    #[test]
    fn markdown_reads_as_a_reader_sees_it() {
        let page = "# Title\n\n**Bold** and _em_ with `code`, a [link](https://x.org) and \
                    [![badge](https://img)](https://ci).\n- item one\n- [ ] a task\n| a | b |\n|---|---|\n";
        assert_eq!(
            squash(&readable(page)),
            "Title Bold and em with code, a link and badge. item one a task a b"
        );
    }

    #[test]
    fn html_reads_as_its_text() {
        let page = "<!DOCTYPE html><html><head><style>p { x: 1 }</style><script>let a = \"<p>\";</script></head>\
                    <body><!-- hidden --><p class=\"a>b\">Fish&nbsp;&amp; chips&#33; &#x41;</p></body></html>";
        assert_eq!(squash(&readable(page)), "Fish & chips! A");
    }

    #[test]
    fn a_mark_left_alone_by_a_tag_is_not_text() {
        let found = run(
            "*It is GPU accelerated, made in <a href=\"x\">Rust</a>*\n",
            "terminal",
            &[],
            &[],
        );
        assert_eq!(found[0].2, "It is GPU accelerated, made in Rust");
    }

    #[test]
    fn escaped_marks_read_as_themselves() {
        assert_eq!(
            readable("AMDGPU\\_TOP, press \\\\ to split"),
            "AMDGPU_TOP, press \\ to split"
        );
        assert_eq!(readable("in `C:\\.config` now\\\nnext"), "in C:\\.config now\nnext");
    }

    #[test]
    fn snake_case_keeps_its_underscores() {
        assert_eq!(readable("use *snake_case* names"), "use snake_case names");
    }

    #[test]
    fn a_quote_is_found_across_lines_and_markup() {
        let page = "It has **GPU\nrendering** and [tabs](docs/tabs.md).";
        assert!(quote_on_page("It has GPU rendering and tabs.", page));
        assert!(!quote_on_page("It has tabs.", page));
        assert!(!quote_on_page("  ", page));
    }

    #[test]
    fn blob_links_fetch_the_raw_file() {
        assert_eq!(
            raw_url("https://github.com/o/r/blob/abc/docs/README.md#tabs"),
            "https://raw.githubusercontent.com/o/r/abc/docs/README.md"
        );
        assert_eq!(raw_url("https://example.org/docs#x"), "https://example.org/docs");
        assert_eq!(raw_url("https://github.com/o/r"), "https://github.com/o/r");
    }

    #[test]
    fn a_feature_named_in_a_sentence_becomes_a_draft() {
        let found = run(
            "# R\n\nR is a terminal. It is GPU accelerated and has a tab bar.\n",
            "terminal",
            &[],
            &[],
        );
        assert_eq!(
            found,
            vec![
                (
                    "gpu-rendering".into(),
                    State::Yes,
                    "It is GPU accelerated and has a tab bar.".into()
                ),
                (
                    "tabs".into(),
                    State::Yes,
                    "It is GPU accelerated and has a tab bar.".into()
                ),
            ]
        );
        let first = &suggest(
            &features(),
            &Sources {
                category: Some("terminal"),
                repository: "https://github.com/o/r",
                readme: Some((EVIDENCE, "# R\n\n## Features\n\n- Tabbed windows\n")),
                topics: &[],
                claimed: &[],
            },
        )[0];
        assert_eq!(first.headings, vec!["R".to_string(), "Features".to_string()]);
        assert_eq!(first.claim.source, Source::Extracted);
        assert_eq!(first.claim.evidence, EVIDENCE);
        assert_eq!(first.claim.checked, None);
    }

    #[test]
    fn negations_and_limits_give_no_draft() {
        let readme = "R doesn't have a tab bar. Unlike others, it is not GPU accelerated.\n\n\
                      Split panes are not supported.\n\n## Limitations\n\n- Themes\n\n\
                      ## Comparison\n\nOthers have sync.\n";
        assert_eq!(run(readme, "terminal", &[], &[]), vec![]);
    }

    #[test]
    fn planned_work_is_planned_and_done_work_is_yes() {
        let readme = "## Roadmap\n\n- [ ] Tab bar\n- [x] Split panes\n- Themes\n\n## Later\n\n\
                      Cloud sync is not yet there.\n";
        assert_eq!(
            run(readme, "terminal", &[], &[]),
            vec![
                ("tabs".into(), State::Planned, "Tab bar".into()),
                ("splits".into(), State::Yes, "Split panes".into()),
                ("themes".into(), State::Planned, "Themes".into()),
                ("sync".into(), State::Planned, "Cloud sync is not yet there.".into()),
            ]
        );
    }

    #[test]
    fn only_features_for_the_category_and_without_a_claim() {
        let readme = "It has ligatures, a tab bar and themes.\n";
        let found = run(readme, "games", &[], &["tabs"]);
        assert_eq!(found, vec![("themes".into(), State::Yes, readme.trim().into())]);
    }

    #[test]
    fn the_first_good_sentence_wins_and_long_ones_are_skipped() {
        let long = format!("Split panes {}.", "and more ".repeat(40));
        let readme = format!("{long} Split panes are here. Split panes again.\n");
        assert_eq!(
            run(&readme, "terminal", &[], &[]),
            vec![("splits".into(), State::Yes, "Split panes are here.".into())]
        );
    }

    #[test]
    fn code_blocks_tables_and_questions_are_not_sentences() {
        let readme = "```\nset tabbed on\n```\n\n| Tabbed | yes |\n|---|---|\n\nDoes it have themes?\n";
        assert_eq!(run(readme, "terminal", &[], &[]), vec![]);
    }

    #[test]
    fn topics_that_name_a_feature_are_upstream_drafts() {
        let found = suggest(
            &features(),
            &Sources {
                category: Some("terminal"),
                repository: "https://github.com/o/r",
                readme: Some((EVIDENCE, "It has a tab bar.")),
                topics: &[
                    "gpu-accelerated".into(),
                    "tab".into(),
                    "rust".into(),
                    "ai-agents".into(),
                ],
                claimed: &[],
            },
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].claim.feature, "gpu-rendering");
        assert_eq!(found[0].claim.source, Source::Upstream);
        assert_eq!(found[0].claim.evidence, "https://github.com/o/r");
        assert_eq!(found[0].claim.quote.as_deref(), Some("gpu-accelerated"));
        assert_eq!(found[1].claim.source, Source::Extracted);
    }

    #[test]
    fn loose_words_code_and_file_types_give_no_draft() {
        let readme = "Sandboxes for AI agents. Uses the GPU for compute. Ribbon tabs.\n\n\
                      Set theme.dark=true in ~/.config/r/themes.toml. Reads theme files.\n";
        assert_eq!(run(readme, "terminal", &[], &[]), vec![]);
    }

    #[test]
    fn a_word_must_be_the_term_or_its_plural() {
        let readme = "It has a tab bars. Fast syncing. The pane splits up the work.\n";
        assert_eq!(
            run(readme, "terminal", &[], &[]),
            vec![
                ("tabs".into(), State::Yes, "It has a tab bars.".into()),
                ("sync".into(), State::Yes, "Fast syncing.".into()),
            ]
        );
    }

    #[test]
    fn a_heading_of_features_and_roadmap_says_neither() {
        let readme = "## Features and roadmap\n\n- Themes\n- [ ] Tab bar\n";
        assert_eq!(
            run(readme, "terminal", &[], &[]),
            vec![("tabs".into(), State::Planned, "Tab bar".into())]
        );
    }

    #[test]
    fn a_list_under_a_line_about_gaps_gives_no_draft() {
        let readme = "The biggest gaps today:\n\n- Themes. Few so far.\n\nPlanned:\n\n- Tab bar\n\n\
                      It has, but is not limited to:\n\n- Split panes\n";
        assert_eq!(
            run(readme, "terminal", &[], &[]),
            vec![
                ("tabs".into(), State::Planned, "Tab bar".into()),
                ("splits".into(), State::Yes, "Split panes".into()),
            ]
        );
    }

    #[test]
    fn install_and_contributing_sections_give_no_draft() {
        let readme = "## Installation\n\nThemes are in the package.\n\n## Contributing\n\nAdd a tab bar.\n";
        assert_eq!(run(readme, "terminal", &[], &[]), vec![]);
    }

    #[test]
    fn sentences_split_at_their_ends_only() {
        assert_eq!(
            sentences("Fast, e.g. very fast. Has v1.2 now! Really? yes."),
            vec!["Fast, e.g. very fast.", "Has v1.2 now!", "Really? yes."]
        );
    }

    #[test]
    fn setext_headings_and_task_boxes_are_read() {
        let found = blocks("Roadmap\n=======\n\n* [ ] tabs\n  in a bar\n");
        assert_eq!(found[0].kind, Kind::Heading);
        assert_eq!(found[1].kind, Kind::Item(Some(false)));
        assert_eq!(found[1].text, "tabs in a bar");
        assert_eq!(found[1].headings, vec!["Roadmap".to_string()]);
    }
}
