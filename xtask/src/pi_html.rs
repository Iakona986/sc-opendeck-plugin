//! Reads the property inspector's `pi.html`: each action's section, its settings and its pickers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context as _, Result};

use crate::manifest::PLUGIN_UUID;

/// Every action's section, keyed by the full action UUID.
#[derive(Debug, Default)]
pub struct Inspector {
    sections: BTreeMap<String, Section>,
}

#[derive(Debug, Default)]
pub struct Section {
    /// Every `data-setting` name in the section.
    pub settings: BTreeSet<String>,
    /// Each `<select>`'s options in document order; empty when `pi.js` fills them at run time.
    pub selects: BTreeMap<String, Vec<PiOption>>,
    /// The settings edited by a `[data-colour]` control.
    pub colours: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiOption {
    pub value: String,
    pub text: String,
}

impl Inspector {
    pub fn section(&self, action_uuid: &str) -> Option<&Section> {
        self.sections.get(action_uuid)
    }
}

pub fn path(root: &Path) -> PathBuf {
    root.join(format!("{PLUGIN_UUID}.sdPlugin"))
        .join("propertyinspector/pi.html")
}

pub fn read(root: &Path) -> Result<Inspector> {
    let path = path(root);
    let html =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    parse(&html).with_context(|| format!("reading {}", path.display()))
}

pub fn parse(html: &str) -> Result<Inspector> {
    const OPEN: &str = "<section data-action=\"";
    let mut sections = BTreeMap::new();
    for (at, _) in html.match_indices(OPEN) {
        let rest = &html[at + OPEN.len()..];
        let (action, rest) = rest
            .split_once('"')
            .with_context(|| format!("the section at byte {at} has an unterminated data-action"))?;
        let body = rest.split_once("</section>").map_or(rest, |(body, _)| body);
        let section = read_section(body).with_context(|| format!("the section for {action}"))?;
        if sections.insert(action.to_owned(), section).is_some() {
            bail!("two sections for {action}");
        }
    }
    Ok(Inspector { sections })
}

fn read_section(body: &str) -> Result<Section> {
    let mut section = Section {
        settings: data_settings(body)?,
        ..Section::default()
    };
    let mut cursor = 0;
    while let Some(tag) = next_tag(body, cursor)? {
        cursor = tag.end;
        let Some(setting) = tag.attribute("data-setting") else {
            continue;
        };
        if tag.has("data-colour") {
            section.colours.insert(setting.to_owned());
        }
        if tag.name == "select" {
            let inner = &body[tag.end..];
            let close = inner
                .find("</select>")
                .with_context(|| format!("the `{setting}` select is never closed"))?;
            let options = select_options(&inner[..close])
                .with_context(|| format!("the `{setting}` select"))?;
            if section
                .selects
                .insert(setting.to_owned(), options)
                .is_some()
            {
                bail!("two selects write `{setting}`");
            }
            cursor = tag.end + close;
        }
    }
    Ok(section)
}

fn select_options(inner: &str) -> Result<Vec<PiOption>> {
    let mut options = Vec::new();
    let mut cursor = 0;
    while let Some(tag) = next_tag(inner, cursor)? {
        cursor = tag.end;
        if tag.name != "option" {
            continue;
        }
        let rest = &inner[tag.end..];
        let close = rest
            .find("</option>")
            .context("an option is never closed")?;
        let text = collapse(&decode(&rest[..close]));
        let value = tag.attribute("value").map_or_else(|| text.clone(), decode);
        options.push(PiOption { value, text });
        cursor = tag.end + close;
    }
    Ok(options)
}

fn decode(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

type Attribute<'a> = (&'a str, Option<&'a str>);

struct Tag<'a> {
    name: String,
    attributes: Vec<Attribute<'a>>,
    end: usize,
}

impl<'a> Tag<'a> {
    fn attribute(&self, name: &str) -> Option<&'a str> {
        self.attributes
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| *value)
    }

    fn has(&self, name: &str) -> bool {
        self.attributes
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case(name))
    }
}

fn next_tag(html: &str, from: usize) -> Result<Option<Tag<'_>>> {
    let mut at = from;
    loop {
        let Some(open) = html[at..].find('<').map(|offset| at + offset) else {
            return Ok(None);
        };
        let rest = &html[open + 1..];
        if rest.starts_with("!--") {
            let close = rest
                .find("-->")
                .with_context(|| format!("a comment at byte {open} is never closed"))?;
            at = open + 1 + close + 3;
            continue;
        }
        let name_len = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        if name_len == 0 {
            let close = rest
                .find('>')
                .with_context(|| format!("a tag at byte {open} is never closed"))?;
            at = open + 1 + close + 1;
            continue;
        }
        let name = rest[..name_len].to_ascii_lowercase();
        let (attributes, consumed) = attributes(&rest[name_len..])
            .with_context(|| format!("the <{name}> at byte {open}"))?;
        return Ok(Some(Tag {
            name,
            attributes,
            end: open + 1 + name_len + consumed,
        }));
    }
}

fn attributes(text: &str) -> Result<(Vec<Attribute<'_>>, usize)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    loop {
        while at < bytes.len() && (bytes[at].is_ascii_whitespace() || bytes[at] == b'/') {
            at += 1;
        }
        match bytes.get(at) {
            None => bail!("the tag is never closed"),
            Some(b'>') => return Ok((found, at + 1)),
            Some(_) => {}
        }
        let start = at;
        while at < bytes.len()
            && !matches!(bytes[at], b'=' | b'>' | b'/')
            && !bytes[at].is_ascii_whitespace()
        {
            at += 1;
        }
        let name = &text[start..at];
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if bytes.get(at) != Some(&b'=') {
            found.push((name, None));
            continue;
        }
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let value = match bytes.get(at) {
            Some(&quote @ (b'"' | b'\'')) => {
                let close = text[at + 1..]
                    .find(quote as char)
                    .with_context(|| format!("the `{name}` value has no closing quote"))?;
                let value = &text[at + 1..at + 1 + close];
                at += close + 2;
                value
            }
            _ => {
                let start = at;
                while at < bytes.len() && bytes[at] != b'>' && !bytes[at].is_ascii_whitespace() {
                    at += 1;
                }
                &text[start..at]
            }
        };
        found.push((name, Some(value)));
    }
}

/// Every `data-setting` attribute value in `html`.
pub fn data_settings(html: &str) -> Result<BTreeSet<String>> {
    const ATTRIBUTE: &str = "data-setting";
    let mut names = BTreeSet::new();
    for (at, _) in html.match_indices(ATTRIBUTE) {
        let rest = html[at + ATTRIBUTE.len()..].trim_start();
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let quote = value
            .chars()
            .next()
            .filter(|quote| matches!(quote, '"' | '\''))
            .with_context(|| format!("a `{ATTRIBUTE}` at byte {at} has an unquoted value"))?;
        let value = &value[1..];
        let end = value
            .find(quote)
            .with_context(|| format!("a `{ATTRIBUTE}` at byte {at} has no closing quote"))?;
        names.insert(value[..end].to_owned());
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(value: &str, text: &str) -> PiOption {
        PiOption {
            value: value.to_owned(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_select_s_options_are_read_in_order() {
        let html = r#"<section data-action="com.example.gauge" hidden>
  <select id="gauge-visual" data-setting="visual"><option value="">Default for the field</option>
    <option value="none">None &mdash; number &amp; nothing &lt;else&gt;</option>
    <option value="tape" data-show-when="field_id=speed">Tape</option></select>
  <input type="checkbox" data-setting="see_through">
  <span data-colour data-setting="accent_color" data-default="role:accent"></span>
</section>"#;
        let inspector = parse(html).expect("the fragment parses");
        let section = inspector.section("com.example.gauge").expect("the section");
        assert_eq!(
            section.selects["visual"],
            vec![
                option("", "Default for the field"),
                option("none", "None &mdash; number & nothing <else>"),
                option("tape", "Tape"),
            ]
        );
        assert_eq!(
            section.settings,
            BTreeSet::from(["visual", "see_through", "accent_color"].map(str::to_owned))
        );
        assert_eq!(section.colours, BTreeSet::from(["accent_color".to_owned()]));
    }

    #[test]
    fn an_option_value_keeps_its_spaces_and_its_text_collapses() {
        let html = "<section data-action=\"com.example.k\"><select data-setting=\"s\"><option value=\"a  b&amp;c\">\n  One\n  two </option></select></section>";
        let inspector = parse(html).expect("the fragment parses");
        let section = inspector.section("com.example.k").expect("the section");
        assert_eq!(section.selects["s"], vec![option("a  b&c", "One two")]);
    }

    #[test]
    fn options_filled_at_run_time_read_as_empty() {
        let html = r#"<section data-action="com.example.trigger"><select id="trigger-action" data-setting="action_name"></select></section>"#;
        let inspector = parse(html).expect("the fragment parses");
        let section = inspector
            .section("com.example.trigger")
            .expect("the section");
        assert_eq!(section.selects["action_name"], Vec::new());
    }

    #[test]
    fn the_shipped_inspector_has_a_section_per_action() {
        let inspector = read(&crate::root()).expect("pi.html reads");
        for uuid in crate::manifest::action_uuids() {
            assert!(inspector.section(&uuid).is_some(), "no section for {uuid}");
        }
        let gauge = inspector
            .section(&crate::manifest::action_uuid("gauge"))
            .expect("the gauge section");
        assert!(gauge.selects["visual"]
            .iter()
            .any(|option| option.value == "ring"));
        assert!(gauge.colours.contains("accent_color"));
    }

    #[test]
    fn data_settings_are_read_with_either_quote_and_loose_spacing() {
        let html = "<a data-setting=\"one\"> <b data-setting = 'two'> [data-setting] <c data-settings=\"x\">";
        let names = data_settings(html).expect("the attributes parse");
        assert_eq!(names, BTreeSet::from(["one".to_owned(), "two".to_owned()]));
        assert!(data_settings("<a data-setting=one>").is_err());
        assert!(data_settings("<a data-setting=\"one>").is_err());
    }
}
