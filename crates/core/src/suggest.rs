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
        for block in blocks(text).into_iter().filter(|b| !is_not_prose(&b.text)) {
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
        if let Some(feature) = topic_feature(&vocabulary, topic)
            && wanted(feature, &found)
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

/// Whether a README at `path` is Markdown, which is all [`suggest`] reads:
/// `.md`, `.markdown`, `.mdown` or no extension. AsciiDoc, reStructuredText
/// and Org files have headings and blocks of their own.
pub fn is_markdown(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        None => true,
        Some((_, ext)) => matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdown"),
    }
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

/// Whether `quote` is on `page` as a reader sees it (see [`readable`]),
/// word for word and starting and ending at word edges, with whitespace
/// collapsed in both.
pub fn quote_on_page(quote: &str, page: &str) -> bool {
    Page::new(page).has(quote)
}

/// Whether `quote` is one of a repository's GitHub topics, word for word:
/// `self-hosted` and `self hosted` are the same topic.
pub fn quote_in_topics(quote: &str, topics: &[String]) -> bool {
    let quote: Vec<String> = words_of(quote).collect();
    !quote.is_empty() && topics.iter().any(|t| words_of(t).eq(quote.iter().cloned()))
}

/// A page read once, for checking many quotes.
struct Page {
    seen: String,
}

impl Page {
    fn new(text: &str) -> Self {
        Page {
            seen: squash(&readable(text)),
        }
    }

    fn has(&self, quote: &str) -> bool {
        let quote = squash(quote);
        !quote.is_empty() && contains_at_word_edges(&self.seen, &quote)
    }
}

/// Whether `part` is in `text` where a word does not go on past either of
/// its ends: "tui" is not in "intuitive".
fn contains_at_word_edges(text: &str, part: &str) -> bool {
    let (first, last) = (part.chars().next(), part.chars().next_back());
    let joins = |outer: Option<char>, inner: Option<char>| {
        outer.is_some_and(char::is_alphanumeric) && inner.is_some_and(char::is_alphanumeric)
    };
    let mut from = 0;
    while let Some(at) = text[from..].find(part).map(|i| from + i) {
        let before = text[..at].chars().next_back();
        let after = text[at + part.len()..].chars().next();
        if !joins(before, first) && !joins(after, last) {
            return true;
        }
        from = at + first.map_or(1, char::len_utf8);
    }
    false
}

/// Runs of whitespace as one space, and none at either end.
pub fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of a Markdown or HTML page as a reader sees it, one source line
/// per line: no tags (nor scripts and styles), comments, images, link
/// reference definitions or emoji shortcodes, entities decoded, links as
/// their text, and no emphasis marks, code ticks, heading hashes, list
/// markers, task boxes or table pipes.
pub fn readable(page: &str) -> String {
    let text = without_escapes(&without_markup(page));
    let text = text.replace("**", "").replace("__", "").replace('`', "");
    let lines: Vec<String> = text.lines().map(without_line_marks).collect();
    without_emphasis(&lines.join("\n"))
}

/// The page with tags, entities, images and link targets gone, lines kept.
/// Code in a Markdown page stays as it is written.
fn without_markup(page: &str) -> String {
    if looks_like_html(page) {
        return unescape(&html_text(page));
    }
    let (text, code) = code_hidden(page);
    let (text, labels) = without_reference_definitions(&text);
    let text = shortcut_links_as_text(&without_links(&unescape(&without_tags(&text))), &labels);
    code_shown(&without_shortcodes(&text), &code)
}

fn looks_like_html(page: &str) -> bool {
    let start: String = page.chars().take(2000).collect::<String>().to_lowercase();
    start.contains("<html") || start.contains("<!doctype html")
}

/// Marks where a piece of code was taken out of a page, around its number.
const CODE_START: char = '\u{e000}';
const CODE_END: char = '\u{e001}';

/// The page with each fenced code block and code span as a mark, and the
/// code they stand for, so markup is not read inside code.
fn code_hidden(page: &str) -> (String, Vec<String>) {
    let mut text = String::with_capacity(page.len());
    let mut code = Vec::new();
    let mut prose = String::new();
    let mut lines = page.split_inclusive('\n');
    while let Some(line) = lines.next() {
        let Some(mark) = fence(line.trim()) else {
            prose.push_str(line);
            continue;
        };
        text.push_str(&spans_hidden(&std::mem::take(&mut prose), &mut code));
        let mut block = line.to_string();
        for line in lines.by_ref() {
            block.push_str(line);
            if line.trim().starts_with(mark.as_str()) {
                break;
            }
        }
        let newline = block.ends_with('\n');
        text.push_str(&code_mark(code.len()));
        code.push(block.trim_end_matches('\n').to_string());
        if newline {
            text.push('\n');
        }
    }
    text.push_str(&spans_hidden(&prose, &mut code));
    (text, code)
}

/// The text with each code span as a mark: a run of backticks up to the
/// next run as long, within one paragraph.
fn spans_hidden(text: &str, code: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('`') {
        out.push_str(&rest[..at]);
        let ticks = rest[at..].chars().take_while(|c| *c == '`').count();
        let after = &rest[at + ticks..];
        let paragraph = &after[..after.find("\n\n").unwrap_or(after.len())];
        match closing_ticks(paragraph, ticks) {
            Some(end) => {
                out.push_str(&code_mark(code.len()));
                code.push(rest[at..at + ticks + end + ticks].to_string());
                rest = &after[end + ticks..];
            }
            None => {
                out.push_str(&rest[at..at + ticks]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Where the first run of exactly `ticks` backticks in `text` starts.
fn closing_ticks(text: &str, ticks: usize) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find('`').map(|i| from + i) {
        let run = text[at..].chars().take_while(|c| *c == '`').count();
        if run == ticks {
            return Some(at);
        }
        from = at + run;
    }
    None
}

fn code_mark(n: usize) -> String {
    format!("{CODE_START}{n}{CODE_END}")
}

/// The text with every code mark back as the code it stands for.
fn code_shown(text: &str, code: &[String]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(CODE_START) {
        out.push_str(&rest[..at]);
        let after = &rest[at + CODE_START.len_utf8()..];
        let piece = after
            .find(CODE_END)
            .and_then(|end| Some((after[..end].parse::<usize>().ok()?, end)))
            .and_then(|(n, end)| Some((code.get(n)?, end)));
        match piece {
            Some((piece, end)) => {
                out.push_str(piece);
                rest = &after[end + CODE_END.len_utf8()..];
            }
            None => rest = after,
        }
    }
    out.push_str(rest);
    out
}

/// The text without `[label]: target` lines, which only give links their
/// targets and are not shown. Footnotes (`[^1]: ...`) are shown and stay.
/// Also gives the labels they define, as [`label_key`] writes them.
fn without_reference_definitions(text: &str) -> (String, Vec<String>) {
    let mut labels = Vec::new();
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| match reference_label(line) {
            Some(label) => {
                labels.push(label_key(label));
                ""
            }
            None => line,
        })
        .collect();
    (lines.join("\n"), labels)
}

/// The label of the link reference definition on `line`, if it is one.
fn reference_label(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(' ');
    if line.len() - rest.len() > 3 || !rest.starts_with('[') || rest.starts_with("[^") {
        return None;
    }
    let close = rest.find(']')?;
    let defines = close > 1
        && rest[close + 1..]
            .strip_prefix(':')
            .is_some_and(|target| target.starts_with(char::is_whitespace) && !target.trim().is_empty());
    defines.then(|| &rest[1..close])
}

/// A link label as references match it: case and runs of whitespace do not
/// matter.
fn label_key(label: &str) -> String {
    squash(label).to_lowercase()
}

/// `[label]` as its text, and `![label]` as nothing, where a definition
/// gives the label a target: "download [PDF]" reads "download PDF".
fn shortcut_links_as_text(text: &str, labels: &[String]) -> String {
    if labels.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        let (before, from) = rest.split_at(at);
        let label = from[1..].find(']').map(|end| &from[1..1 + end]);
        match label.filter(|l| !l.contains('[') && labels.contains(&label_key(l))) {
            Some(label) => {
                match before.strip_suffix('!') {
                    Some(before) => out.push_str(before),
                    None => {
                        out.push_str(before);
                        out.push_str(label);
                    }
                }
                rest = &from[label.len() + 2..];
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

/// The text of an HTML document: tags gone (a space for those that break
/// the text, nothing for inline ones such as `code`), comments and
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
            out.push_str(tag_gap(&name));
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

/// What a tag leaves in the text: nothing for one inside a line of text,
/// such as `<code>` or `<a>`, and a space for one that breaks the text.
fn tag_gap(name: &str) -> &'static str {
    const INLINE: [&str; 31] = [
        "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font", "g-emoji", "i", "img",
        "ins", "kbd", "mark", "picture", "q", "s", "samp", "small", "source", "span", "strike", "strong", "sub", "sup",
        "tt", "u",
    ];
    if INLINE.contains(&name) { "" } else { " " }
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

/// Inline HTML in a Markdown page as a reader sees it: tags and comments
/// gone, autolinks (`<https://...>`) as their address. A `<` that starts
/// none of them, as in `size <5 MB` or `a < b`, is text.
fn without_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let paragraph = &after[..after.find("\n\n").unwrap_or(after.len())];
        let (kept, used) = if let Some(comment) = after.strip_prefix("!--") {
            let end = comment.find("-->").map_or(comment.len(), |e| e + 3);
            (String::new(), 3 + end)
        } else if let Some(len) = autolink(paragraph) {
            (paragraph[..len].to_string(), len + 1)
        } else if let Some((name, end)) = markdown_tag(paragraph) {
            (tag_gap(&name).to_string(), end + 1)
        } else {
            out.push('<');
            rest = after;
            continue;
        };
        out.push_str(&kept);
        out.extend(after[..used].chars().filter(|c| *c == '\n'));
        rest = &after[used..];
    }
    out.push_str(rest);
    out
}

/// The length of the address of the autolink `text` starts (after its
/// `<`): a URI or an email address up to `>`.
fn autolink(text: &str) -> Option<usize> {
    let end = text.find('>')?;
    let inner = &text[..end];
    if inner.is_empty() || inner.contains(|c: char| c.is_whitespace() || c == '<') {
        return None;
    }
    let uri = inner.split_once(':').is_some_and(|(scheme, _)| {
        (2..=32).contains(&scheme.len())
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    let email = inner
        .split_once('@')
        .is_some_and(|(user, host)| !user.is_empty() && host.contains('.') && !host.contains('@'));
    (uri || email).then_some(end)
}

/// The name of the open or close tag `text` starts (after its `<`), and
/// where its `>` is: a letter starts the name, and a space, `/` or `>`
/// ends it.
fn markdown_tag(text: &str) -> Option<(String, usize)> {
    let name = tag_name(text)?;
    let after = &text[usize::from(text.starts_with('/')) + name.len()..];
    if !after.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
        return None;
    }
    Some((name, tag_end(text)?))
}

/// Emoji shortcodes such as `:rocket:` gone: GitHub shows them as pictures.
/// A colon inside a word or after another colon, as in `12:30:00` or
/// `std::fs`, is text.
fn without_shortcodes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut before: Option<char> = None;
    while let Some(at) = rest.find(':') {
        out.push_str(&rest[..at]);
        before = rest[..at].chars().next_back().or(before);
        let after = &rest[at + 1..];
        let len = after
            .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '+' | '-')))
            .unwrap_or(after.len());
        let name = &after[..len];
        let next = after[len..].strip_prefix(':').map(|tail| tail.chars().next());
        let named = name.contains(|c: char| c.is_ascii_lowercase()) || matches!(name, "+1" | "-1");
        let shortcode = next.is_some_and(|next| !next.is_some_and(char::is_alphanumeric))
            && named
            && !before.is_some_and(|c| c.is_alphanumeric() || c == ':');
        if shortcode {
            rest = &after[len + 1..];
        } else {
            out.push(':');
            before = Some(':');
            rest = after;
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

/// Markdown links as their text and images as nothing, also when one holds
/// another, as a badge in a link does.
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

/// `[text](target)` and `[text][ref]` as their text and `![text](target)`
/// as nothing, once.
fn links_as_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        let (before, from) = rest.split_at(at);
        let image = before.ends_with('!');
        match link(&from[1..]) {
            Some((label, used)) => {
                if image {
                    out.push_str(&before[..before.len() - 1]);
                } else {
                    out.push_str(before);
                    out.push_str(label);
                }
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
    /// Whether the first of `headings` is the page's title, which names the
    /// app ("Tick: a todo app") rather than a part of the page.
    titled: bool,
    /// For a list item, the last sentence of the paragraph that ends in a
    /// colon right above its list: "The biggest gaps today:".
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
    /// Level, title, and whether it is the page's title.
    headings: Vec<(usize, String, bool)>,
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
        let first = level == 1 && !self.done.iter().any(|b| b.kind == Kind::Heading);
        self.headings.retain(|(l, _, _)| *l < level);
        let title = inline(title);
        self.headings.push((level, title.clone(), first));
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
            headings: self.headings.iter().map(|(_, h, _)| h.clone()).collect(),
            titled: self.headings.first().is_some_and(|(_, _, title)| *title),
            lead: if item { self.lead.clone() } else { None },
            kind,
        });
        if kind == Kind::Paragraph && text.ends_with(':') {
            self.lead = sentences(&text).last().map(|s| s.to_string());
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
const MORE_NEGATIONS: &[&str] = &[
    "lacks",
    "lack",
    "lacking",
    "unlike",
    "never",
    "cannot",
    "nor",
    "removed",
    "dropped",
    "deprecated",
    "missing",
    "unsupported",
    "unavailable",
];

/// Verbs that say a feature is missing when "t" follows: words are split at
/// the apostrophe, so "doesn't" reads as "doesn" and "t".
const NEGATED_VERBS: [&str; 10] = [
    "doesn", "don", "isn", "won", "aren", "can", "didn", "hasn", "haven", "wasn",
];

/// Words in a heading that say what is under it is not what the app does
/// now: its limits, other projects, steps to follow, or how to install,
/// build or fund it.
const NOT_FEATURES: &[&[&str]] = &[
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
    &["how", "to", "build"],
    &["compiling"],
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
    &["release", "notes"],
    &["what", "s", "new"],
    &["news"],
    &["star", "history"],
    &["experimental"],
    &["unstable"],
    &["disclaimer"],
    &["disclaimers"],
    &["packaging"],
    &["ideas"],
    &["benchmark"],
    &["benchmarks"],
    &["table", "of", "contents"],
    &["contents"],
];

/// Words that, in a heading, say what is under it is not what the app does:
/// "What this is, and isn't". A lead line can say "but is not limited to".
const NOT_FEATURES_IN_HEADINGS: &[&[&str]] = &[
    &["isn", "t"],
    &["is", "not"],
    &["does", "not"],
    &["doesn", "t"],
    &["do", "not"],
    &["don", "t"],
    &["won", "t"],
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

/// Words that say a feature is still to come. "Soon" says so too, unless
/// it is "as soon as".
const PLANNED: &[&[&str]] = &[
    &["planned"],
    &["planning"],
    &["plan", "to"],
    &["roadmap"],
    &["not", "yet"],
    &["wip"],
    &["work", "in", "progress"],
    &["is", "in", "progress"],
    &["are", "in", "progress"],
    &["still", "in", "progress"],
    &["under", "development"],
    &["wishlist"],
    &["wish", "list"],
    &["help", "wanted"],
    &["upcoming"],
    &["eventually"],
    &["someday"],
    &["in", "the", "works"],
    &["in", "the", "future"],
    &["future", "release"],
    &["future", "releases"],
    &["future", "version"],
    &["future", "versions"],
    &["future", "update"],
    &["future", "updates"],
    &["would", "like", "to"],
    &["will", "add"],
    &["will", "support"],
    &["will", "be", "added"],
    &["will", "be", "supported"],
    &["will", "be", "available"],
    &["will", "be", "implemented"],
];

/// Words that say a feature is still to come in a heading, besides
/// [`PLANNED`]. In a sentence, "a todo app" is about to-do lists.
const PLANNED_IN_HEADINGS: &[&[&str]] = &[&["todo"], &["future"], &["next", "steps"]];

/// Words that say a feature is there only in part: experimental, off until
/// you turn it on, or only in a paid edition. Those need a person.
const CAVEATS: &[&[&str]] = &[
    &["experimental"],
    &["unstable"],
    &["feature", "flag"],
    &["feature", "flags"],
    &["behind", "a", "flag"],
    &["opt", "in"],
    &["disabled", "by", "default"],
    &["off", "by", "default"],
    &["pro", "version"],
    &["pro", "plan"],
    &["pro", "edition"],
    &["pro", "tier"],
    &["pro", "license"],
    &["premium"],
    &["paid", "plan"],
    &["paid", "version"],
];

/// Words that say what the sentence names comes from a plugin or an
/// extension: "themes are available as a plugin". Only the plugins feature
/// itself is named then.
const ADD_ONS: &[&str] = &["plugin", "plugins", "extension", "extensions", "addon", "addons"];

/// Words that start a new clause: "split panes are planned but themes are
/// done".
const CLAUSE_STARTS: &[&str] = &["but", "while", "whereas", "although", "though", "however"];

/// The features a sentence says the app has or plans, with their state.
fn mentions<'f>(vocabulary: &Vocabulary<'f>, block: &Block, sentence: &str) -> Vec<(&'f Feature, State)> {
    let heading_words: Vec<String> = block.headings.iter().flat_map(|h| words_of(h)).collect();
    let off_topic = NOT_FEATURES
        .iter()
        .chain(NOT_FEATURES_IN_HEADINGS)
        .any(|p| contains(&heading_words, p))
        || block
            .headings
            .iter()
            .any(|h| NOT_FEATURE_HEADINGS.contains(&h.to_lowercase().as_str()));
    let lead: Vec<String> = block.lead.iter().flat_map(|l| words_of(l)).collect();
    let lead_off_topic = NOT_FEATURES.iter().any(|p| contains(&lead, p));
    if off_topic || lead_off_topic || sentence.ends_with('?') {
        return Vec::new();
    }
    let (words, clause) = clauses(&prose(sentence));
    if CAVEATS.iter().any(|p| contains(&words, p)) {
        return Vec::new();
    }
    let sections: Vec<String> = block
        .headings
        .iter()
        .skip(usize::from(block.titled))
        .flat_map(|h| words_of(h))
        .collect();
    let planned_sections = says_planned(&sections) || PLANNED_IN_HEADINGS.iter().any(|p| contains(&sections, p));
    let given = match block.kind {
        Kind::Item(Some(true)) => Some(State::Yes),
        Kind::Item(Some(false)) => Some(State::Planned),
        _ if planned_sections && contains_any(&sections, &["feature", "features"]) => return Vec::new(),
        _ if planned_sections || says_planned(&lead) => Some(State::Planned),
        _ => None,
    };
    let mut found = Vec::new();
    let mut i = 0;
    while i < words.len() {
        match vocabulary.at(&words, i) {
            Some((feature, n)) if named_exactly(feature, &words[i..i + n]) => {
                let ok = !negated(&words, i, i + n)
                    && !names_a_file_type(&words, i + n)
                    && !add_on_elsewhere(&words, i, i + n);
                if ok {
                    let near = planned_near(&words, &clause, i, i + n);
                    let state = given.unwrap_or(if near { State::Planned } else { State::Yes });
                    found.push((feature, state));
                }
                i += n;
            }
            _ => i += 1,
        }
    }
    found
}

/// The words of a sentence, and for each the clause it is in: a clause
/// ends at a semicolon and before a word such as "but".
fn clauses(text: &str) -> (Vec<String>, Vec<usize>) {
    let (mut words, mut clause) = (Vec::new(), Vec::new());
    let mut n = 0;
    for part in text.split(';') {
        for word in words_of(part) {
            if CLAUSE_STARTS.contains(&word.as_str()) {
                n += 1;
            }
            words.push(word);
            clause.push(n);
        }
        n += 1;
    }
    (words, clause)
}

/// Whether a word outside `start..end` says something comes from a plugin
/// or an extension, or the words name one the app is: "a Cargo plugin for
/// linting".
fn add_on_elsewhere(words: &[String], start: usize, end: usize) -> bool {
    let add_on =
        |k: usize| ADD_ONS.contains(&words[k].as_str()) || (words[k] == "ons" && k > 0 && words[k - 1] == "add");
    let is_one = add_on(end - 1) && !words[end - 1].ends_with('s') && words.get(end).is_some_and(|w| w == "for");
    is_one || (0..words.len()).filter(|k| !(start..end).contains(k)).any(add_on)
}

/// Topics that say what an app does, not what it is about: an app tagged
/// `android` or `wasm` may only work with them, and one tagged `plugin` is
/// one.
const FEATURE_TOPICS: &[&str] = &[
    "auto-update",
    "cloud-sync",
    "code-formatter",
    "command-palette",
    "e2ee",
    "end-to-end-encryption",
    "formatter",
    "full-text-search",
    "fuzzy-finder",
    "fuzzy-search",
    "gpu-accelerated",
    "gpu-acceleration",
    "gpu-rendering",
    "hot-reload",
    "linter",
    "live-reload",
    "local-first",
    "multiple-cursors",
    "no-telemetry",
    "offline-first",
    "p2p",
    "package-manager",
    "peer-to-peer",
    "prometheus-exporter",
    "self-hosted",
    "semantic-search",
    "shell-completions",
    "single-binary",
    "sixel",
    "static-binary",
    "syntax-highlighting",
    "system-tray",
    "task-runner",
    "terminal-graphics",
    "terminal-multiplexer",
    "terminal-ui",
    "terminal-user-interface",
    "test-runner",
    "text-user-interface",
    "tray-icon",
    "tui",
    "vector-search",
    "vim-keybindings",
    "vim-mode",
    "web-ui",
];

/// The feature a topic names by its id, name or an alias, word for word, if
/// the topic says what the app does.
fn topic_feature<'f>(vocabulary: &Vocabulary<'f>, topic: &str) -> Option<&'f Feature> {
    if !FEATURE_TOPICS.contains(&topic) {
        return None;
    }
    let words: Vec<String> = words_of(topic).collect();
    let (feature, n) = vocabulary.at(&words, 0)?;
    (n == words.len() && (feature.id == topic || named_exactly(feature, &words))).then_some(feature)
}

/// Text that is not sentences about the app: a row of links or the parts
/// of a caption, as in "Website · Docs · Plugins", or a dated changelog
/// entry such as "2026-05-18: Added themes".
fn is_not_prose(text: &str) -> bool {
    let row = text.matches(['·', '•', '|']).count() >= 2;
    let date = text.as_bytes().get(..10).is_some_and(|d| {
        d.iter().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    });
    row || date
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
    !planned_at(words).is_empty()
}

/// Where words say something is still to come, as ranges of words.
fn planned_at(words: &[String]) -> Vec<std::ops::Range<usize>> {
    let mut found: Vec<std::ops::Range<usize>> = PLANNED
        .iter()
        .flat_map(|p| {
            (0..words.len().saturating_sub(p.len() - 1))
                .filter(|k| words[*k..k + p.len()].iter().zip(*p).all(|(a, b)| a == b))
                .map(|k| k..k + p.len())
        })
        .collect();
    let soon = (0..words.len()).filter(|k| words[*k] == "soon" && (*k == 0 || words[k - 1] != "as"));
    found.extend(soon.map(|k| k..k + 1));
    found
}

/// How many words may stand between a feature's name and the words that
/// say it is still to come: "split panes are still in progress", but not
/// "search for logs, traces and soon metrics".
const PLANNED_REACH: usize = 3;

/// Whether words in the same clause as `start..end`, and near it, say it is
/// still to come.
fn planned_near(words: &[String], clause: &[usize], start: usize, end: usize) -> bool {
    planned_at(words).into_iter().any(|at| {
        let gap = if at.start >= end {
            at.start - end
        } else {
            start.saturating_sub(at.end)
        };
        clause[at.start] == clause[start] && gap <= PLANNED_REACH
    })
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
    let out_of_scope = w == "out" && next == Some("of") && words.get(k + 2).is_some_and(|s| s == "scope");
    let left_out = w == "left" && next == Some("out");
    left_out
        || NEGATIONS.contains(&w)
        || MORE_NEGATIONS.contains(&w)
        || (NEGATED_VERBS.contains(&w) && next == Some("t"))
        || out_of_scope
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

[[feature]]
id = "plugins"
name = "Plugins"
aliases = ["plugin", "plugin system"]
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
            "Title Bold and em with code, a link and . item one a task a b"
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
    fn a_bare_angle_bracket_is_text() {
        let readme = "# R\n\nBinary size is <5 MB.\n\n## Limitations\n\n- Crashes on resize -> see #12\n\
                      - Split panes are Linux only\n";
        assert_eq!(run(readme, "terminal", &[], &[]), vec![]);
        assert_eq!(
            squash(&readable(
                "Run `a < b` first.\n\n## Themes\n\nThen `c > d` and `Vec<T>`."
            )),
            "Run a < b first. Themes Then c > d and Vec<T>."
        );
        assert_eq!(
            squash(&readable("Before\n\n```\nif a < b {\n```\n\nThemes > all")),
            "Before if a < b { Themes > all"
        );
        let html = "<html><p>Use ruff&gt;=0.15,&lt;0.16 here.</p><p>Safe fixes &amp; more, use --fix.</p>\
                    <p>Done &gt; ok</p></html>";
        assert!(quote_on_page("Safe fixes & more, use --fix.", html));
        assert!(quote_on_page("Use ruff>=0.15,<0.16 here.", html));
    }

    #[test]
    fn images_and_link_definitions_are_not_text() {
        let readme = "[split view]: https://github.com/o/r/actions/workflows/tests.yml/badge.svg\n\
                      [l3]: https://example.org\n\n![dark mode](img/x.png) [![Tabbed](https://img)](https://ci)\n\n\
                      Sync between devices.\n";
        assert_eq!(
            run(readme, "terminal", &[], &[]),
            vec![("sync".into(), State::Yes, "Sync between devices.".into())]
        );
        assert!(!quote_on_page("dark mode", readme));
        assert!(!quote_on_page("[split view]: https://github.com", readme));
        let page =
            "Docs: [HTML], [PDF] and ![Logo] or [other].\n\n[html]: https://x\n[PDF]: https://y\n[logo]: l.png\n";
        assert_eq!(squash(&readable(page)), "Docs: HTML, PDF and or [other].");
    }

    #[test]
    fn inline_tags_leave_no_space_and_autolinks_keep_their_address() {
        let page = "Open a preview on <kbd>Space</kbd>.\n\nUse <https://x.org/docs> or <me@x.org> for docs.\n\n\
                    One<br>two <!-- a > b --> three.";
        assert_eq!(
            squash(&readable(page)),
            "Open a preview on Space. Use https://x.org/docs or me@x.org for docs. One two three."
        );
        assert!(quote_on_page("Open a preview on Space.", page));
        assert!(!quote_on_page("Open a preview on Space .", page));
        assert!(quote_on_page("Use https://x.org/docs or me@x.org for docs.", page));
        let html = "<!DOCTYPE html><html><body><p>Run <code>uv</code>, then <a href=\"x\">go</a>.</p></body></html>";
        assert_eq!(squash(&readable(html)), "Run uv, then go.");
    }

    #[test]
    fn quotes_match_whole_words_of_the_text_a_reader_sees() {
        assert!(!quote_on_page("tui", "It is intuitive."));
        assert!(quote_on_page("a TUI.", "It has a TUI."));
        let html = "<!DOCTYPE html><html><head><script>flags = 'copilot_a11y_mcp_status'</script></head>\
                    <body><p>A pager.</p></body></html>";
        assert!(!quote_on_page("mcp", html));
        assert!(!quote_on_page("<p>A pager.</p>", html));
        assert!(quote_in_topics("self-hosted", &["rust".into(), "self-hosted".into()]));
        assert!(quote_in_topics("Self hosted", &["self-hosted".into()]));
        assert!(!quote_in_topics("mcp", &["rust".into(), "mcp-server".into()]));
        assert!(!quote_in_topics("", &["rust".into()]));
    }

    #[test]
    fn only_markdown_readmes_are_read() {
        assert!(is_markdown("README.md"));
        assert!(is_markdown("docs/Readme.MARKDOWN"));
        assert!(is_markdown("README"));
        assert!(!is_markdown("README.asciidoc"));
        assert!(!is_markdown("README.adoc"));
        assert!(!is_markdown("README.rst"));
        assert!(!is_markdown("README.org"));
    }

    #[test]
    fn missing_and_planned_wording_gives_no_yes() {
        let missing = [
            "Split panes were removed in version 2.",
            "We dropped support for themes in 0.5.",
            "Split panes are deprecated and will be removed.",
            "Support for split panes is missing.",
            "Themes are unsupported.",
            "Themes are out of scope.",
            "Themes are only in the Pro version.",
            "Split panes are behind a feature flag.",
            "Split panes are experimental.",
            "Rust extensions can add split panes.",
        ];
        for sentence in missing {
            assert_eq!(run(sentence, "terminal", &[], &[]), vec![], "{sentence}");
        }
        let planned = [
            "We would like to add themes in the future.",
            "Themes will be added in a future release.",
            "Split panes are on the wishlist.",
            "Split panes are WIP.",
            "Split panes are still in progress.",
            "Split panes are under development.",
            "Help wanted: themes.",
            "Split panes, soon.",
        ];
        for sentence in planned {
            let found = run(sentence, "terminal", &[], &[]);
            assert!(
                !found.is_empty() && found.iter().all(|(_, state, _)| *state == State::Planned),
                "{sentence}: {found:?}"
            );
        }
        assert_eq!(run("It syncs as soon as you save.", "terminal", &[], &[]), vec![]);
        assert_eq!(
            run(
                "Split panes in every window and soon sync between devices.",
                "terminal",
                &[],
                &[]
            ),
            vec![
                (
                    "splits".into(),
                    State::Yes,
                    "Split panes in every window and soon sync between devices.".into()
                ),
                (
                    "sync".into(),
                    State::Planned,
                    "Split panes in every window and soon sync between devices.".into()
                ),
            ]
        );
        assert_eq!(run("Left out on purpose: themes.", "terminal", &[], &[]), vec![]);
        assert_eq!(
            run("Themes apply as soon as you save.", "terminal", &[], &[]),
            vec![("themes".into(), State::Yes, "Themes apply as soon as you save.".into())]
        );
        assert_eq!(
            run("Themes are available via plugin.", "terminal", &[], &[]),
            vec![("plugins".into(), State::Yes, "Themes are available via plugin.".into())]
        );
        assert_eq!(
            run("Plugins add split panes.", "terminal", &[], &[]),
            vec![("plugins".into(), State::Yes, "Plugins add split panes.".into())]
        );
    }

    #[test]
    fn planned_words_reach_only_their_own_clause_and_lead_line() {
        assert_eq!(
            run("Split panes are planned but themes are done.", "terminal", &[], &[]),
            vec![
                (
                    "splits".into(),
                    State::Planned,
                    "Split panes are planned but themes are done.".into()
                ),
                (
                    "themes".into(),
                    State::Yes,
                    "Split panes are planned but themes are done.".into()
                ),
            ]
        );
        let readme = "# DeckCraft\n\n## What works today\n\nDeckCraft is in alpha, heading for beta (see the \
                      roadmap). Today it can:\n\n- Use themes for every deck\n- Show split panes\n";
        assert_eq!(
            run(readme, "terminal", &[], &[]),
            vec![
                ("splits".into(), State::Yes, "Show split panes".into()),
                ("themes".into(), State::Yes, "Use themes for every deck".into()),
            ]
        );
        let readme = "# Tick: a todo app\n\nIt has themes.\n\n## Features\n\n- Split panes\n- Sync between devices\n\n\
                      ## Todo\n\n- Tab bar\n";
        assert_eq!(
            run(readme, "terminal", &[], &[]),
            vec![
                ("tabs".into(), State::Planned, "Tab bar".into()),
                ("splits".into(), State::Yes, "Split panes".into()),
                ("themes".into(), State::Yes, "It has themes.".into()),
                ("sync".into(), State::Yes, "Sync between devices".into()),
            ]
        );
    }

    #[test]
    fn topics_must_name_a_feature_exactly_and_say_what_the_app_does() {
        let found = run(
            "",
            "terminal",
            &["themes", "syncing", "cloud-sync", "gpu-acceleration", "tabbed", "rust"],
            &[],
        );
        assert_eq!(found, vec![("sync".into(), State::Yes, "cloud-sync".into())]);
    }

    #[test]
    fn disclaimers_packaging_ideas_and_link_rows_give_no_draft() {
        let readme = "# R\n\nWebsite · Docs · Themes · Community\n\nA demo with split panes · theme R Dark · build 1f2e\n\n\
                      - 2026-05-18: Added the dark mode theme\n\n## Disclaimer\n\nKeep a backup of your themes.\n\n\
                      ## Packaging and releases\n\nSync the tab bar offline.\n\n## What this is, and isn't\n\n\
                      Only split panes.\n\n## Ideas for spin-offs\n\nSync between devices.\n\n\
                      ## What it does not cover\n\nThemes.\n\n## Benchmark\n\nWith split panes.\n\n\
                      ## Table of contents\n\n- Tab bar\n";
        assert_eq!(run(readme, "terminal", &[], &[]), vec![]);
        assert_eq!(run("A Cargo plugin for linting.", "terminal", &[], &[]), vec![]);
    }

    #[test]
    fn emoji_shortcodes_are_not_text() {
        assert_eq!(
            squash(&readable(
                ":paintbrush: Themes :+1::tada: at 12:30:00, see std::fs or `:x:`."
            )),
            "Themes at 12:30:00, see std::fs or :x:."
        );
        assert_eq!(
            run("- :crossed_swords: Split panes\n", "terminal", &[], &[]),
            vec![("splits".into(), State::Yes, "Split panes".into())]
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
