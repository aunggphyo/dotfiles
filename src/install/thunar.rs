use crate::common::{Result, fail};
use crate::install::System;
use std::{fs::File, io::BufReader, ops::Range, path::Path};
use xml::{
    attribute::OwnedAttribute,
    reader::{EventReader, ParserConfig, XmlEvent},
    writer::EmitterConfig,
};

pub(super) const ACTIONS_PATH: &str = ".config/Thunar/uca.xml";
pub(super) const HELPERS_PATH: &str = ".config/xfce4/helpers.rc";
const TERMINAL_ACTION_ID: &str = "1703572977408169-1";

struct Actions {
    events: Vec<XmlEvent>,
    terminal: Vec<Range<usize>>,
    closing: usize,
}

impl Actions {
    fn read(bytes: &[u8]) -> Result<Self> {
        let reader = ParserConfig::new()
            .ignore_comments(false)
            .whitespace_to_characters(true)
            .create_reader(bytes);
        let events = reader
            .into_iter()
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut depth = 0;
        let mut start = 0;
        let mut closing = None;
        let mut terminal = Vec::new();
        for (index, event) in events.iter().enumerate() {
            match event {
                XmlEvent::StartElement { name, .. } => {
                    if depth == 0 && name.local_name != "actions" {
                        return fail("Expected a Thunar actions document");
                    }
                    if depth == 1 {
                        start = index;
                    }
                    depth += 1;
                }
                XmlEvent::EndElement { name } => {
                    depth -= 1;
                    if depth == 0 {
                        closing = Some(index);
                    } else if depth == 1 && name.local_name == "action" {
                        let range = start..index + 1;
                        let action = &events[range.clone()];
                        let directory = action.iter().any(|event| {
                            matches!(event, XmlEvent::StartElement { name, .. } if name.local_name == "directories")
                        });
                        if field(action, "unique-id") == Some(TERMINAL_ACTION_ID)
                            || (directory
                                && field(action, "name") == Some("Open Terminal Here")
                                && field(action, "submenu").is_none_or(str::is_empty))
                        {
                            terminal.push(range);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(Self {
            events,
            terminal,
            closing: closing.ok_or("Missing Thunar actions document")?,
        })
    }
}

fn field<'a>(events: &'a [XmlEvent], field: &str) -> Option<&'a str> {
    match &events[field_index(events, field)?] {
        XmlEvent::Characters(value) | XmlEvent::CData(value) => Some(value.trim()),
        _ => None,
    }
}

fn field_index(events: &[XmlEvent], field: &str) -> Option<usize> {
    events
        .windows(2)
        .position(|pair| {
            matches!(pair, [XmlEvent::StartElement { name, .. }, XmlEvent::Characters(_) | XmlEvent::CData(_)]
                if name.local_name == field)
        })
        .map(|index| index + 1)
}

pub(super) fn merge_actions(local: &[u8], incoming: &[u8]) -> Result<Vec<u8>> {
    let local_actions = Actions::read(local)?;
    let shipped = Actions::read(incoming)?;
    let [shipped_range] = shipped.terminal.as_slice() else {
        return fail("Expected one Open Terminal Here action in the snapshot");
    };
    let shipped_action = &shipped.events[shipped_range.clone()];
    let command = field(shipped_action, "command").ok_or("Missing Thunar terminal command")?;
    if let [existing] = local_actions.terminal.as_slice()
        && field(&local_actions.events[existing.clone()], "command") == Some(command)
    {
        return Ok(local.to_vec());
    }

    let events = &local_actions.events;
    // Keep the existing identifier so Thunar's action shortcuts still resolve.
    let preferred = local_actions
        .terminal
        .iter()
        .find(|&range| field(&events[range.clone()], "unique-id") == Some(TERMINAL_ACTION_ID))
        .or_else(|| local_actions.terminal.first());
    let mut action = preferred
        .map(|range| events[range.clone()].to_vec())
        .unwrap_or_else(|| shipped_action.to_vec());
    if let Some(index) = field_index(&action, "command") {
        action[index] = XmlEvent::Characters(command.into());
        // Update the old shipped description, preserving custom wording.
        if field(&action, "description") == Some("Open Kitty in this folder")
            && let Some(index) = field_index(&action, "description")
            && let Some(description) = field(shipped_action, "description")
        {
            action[index] = XmlEvent::Characters(description.into());
        }
    } else {
        action = shipped_action.to_vec();
    }
    let mut output = Vec::new();
    let mut writer = EmitterConfig::new()
        .normalize_empty_elements(false)
        .create_writer(&mut output);
    let mut ranges = local_actions.terminal.iter().peekable();
    let insertion = ranges
        .peek()
        .map_or(local_actions.closing, |range| range.start);
    let mut index = 0;
    while index < events.len() {
        if index == insertion {
            for event in action.iter().filter_map(XmlEvent::as_writer_event) {
                writer.write(event)?;
            }
        }
        if let Some(range) = ranges.peek().filter(|range| range.start == index) {
            index = range.end;
            ranges.next();
        } else {
            if let Some(event) = events[index].as_writer_event() {
                writer.write(event)?;
            }
            index += 1;
        }
    }
    Ok(output)
}

pub(super) fn merge_helpers(local: &[u8], incoming: &[u8]) -> Result<Vec<u8>> {
    let terminal = |line: &str| {
        line.split_once('=')
            .is_some_and(|(key, _)| key.trim() == "TerminalEmulator")
    };
    let preferred = std::str::from_utf8(incoming)?
        .lines()
        .find(|line| terminal(line))
        .ok_or("Missing XFCE terminal helper setting")?;
    let mut output = String::new();
    let mut found = false;
    for line in std::str::from_utf8(local)?.split_inclusive('\n') {
        if terminal(line) {
            if !found {
                output.push_str(preferred);
                let content = line.trim_end_matches(['\r', '\n']);
                output.push_str(&line[content.len()..]);
                found = true;
            }
        } else {
            output.push_str(line);
        }
    }
    if !found {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(preferred);
        output.push('\n');
    }
    Ok(output.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_duplicate_terminal_actions_without_losing_custom_actions() {
        let local = br#"<actions>
<!-- local action -->
<action><name>Project tools</name><unique-id>local-1</unique-id>
<command>run &quot;%f&quot;</command><directories/></action>
<action><name>Open Terminal Here</name><unique-id>local-2</unique-id>
<command>exo-open --launch TerminalEmulator</command><directories/></action>
<action><name>Open Terminal Here</name><unique-id>1703572977408169-1</unique-id>
<command>kitty --directory %f</command><description>Open Kitty in this folder</description>
<directories/></action>
<action><name>Open Terminal Here</name><submenu>Project Tools</submenu>
<command>custom-project-terminal %f</command><directories/></action>
</actions>"#;
        let incoming = include_bytes!("../../.config/Thunar/uca.xml");
        let merged = merge_actions(local, incoming).unwrap();
        let parsed = Actions::read(&merged).unwrap();
        let [terminal] = parsed.terminal.as_slice() else {
            panic!("expected one terminal action");
        };
        assert_eq!(
            field(&parsed.events[terminal.clone()], "command"),
            Some("ghostty --working-directory=%f")
        );
        assert_eq!(
            field(&parsed.events[terminal.clone()], "description"),
            Some("Open Ghostty in this folder")
        );
        assert_eq!(field(&parsed.events, "command"), Some("run \"%f\""));
        assert!(String::from_utf8_lossy(&merged).contains("<!-- local action -->"));
        assert!(String::from_utf8_lossy(&merged).contains("custom-project-terminal %f"));
        assert_eq!(merge_actions(&merged, incoming).unwrap(), merged);
    }

    #[test]
    fn appends_the_terminal_action_when_local_file_has_none() {
        let incoming = include_bytes!("../../.config/Thunar/uca.xml");
        let merged = merge_actions(b"<actions/>", incoming).unwrap();
        assert_eq!(Actions::read(&merged).unwrap().terminal.len(), 1);
    }

    #[test]
    fn retains_the_local_terminal_action_identifier() {
        let local = br#"<actions><action><name>Open Terminal Here</name>
<unique-id>custom-shortcut</unique-id><command>exo-open --launch TerminalEmulator</command>
<directories/></action></actions>"#;
        let incoming = include_bytes!("../../.config/Thunar/uca.xml");
        let merged = merge_actions(local, incoming).unwrap();
        let parsed = Actions::read(&merged).unwrap();
        assert_eq!(field(&parsed.events, "unique-id"), Some("custom-shortcut"));
        assert_eq!(
            field(&parsed.events, "command"),
            Some("ghostty --working-directory=%f")
        );
    }

    #[test]
    fn changes_only_the_terminal_preference_and_collapses_duplicate_keys() {
        let local =
            b"FileManager=Thunar\r\n# note\r\nTerminalEmulator=other\r\nTerminalEmulator=other\r\n";
        let incoming = b"TerminalEmulator=ghostty\n";
        assert_eq!(
            merge_helpers(local, incoming).unwrap(),
            b"FileManager=Thunar\r\n# note\r\nTerminalEmulator=ghostty\r\n"
        );
    }
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Result<&'a str> {
    attributes
        .iter()
        .find(|a| a.name.local_name == name)
        .map(|a| a.value.as_str())
        .ok_or_else(|| format!("Missing Thunar XML attribute {name}").into())
}

struct Property {
    path: String,
    kind: String,
    values: Vec<(String, String)>,
}

pub(crate) fn apply(file: &Path, system: &mut impl System) -> Result<()> {
    let mut parents: Vec<Property> = Vec::new();
    let mut properties = Vec::new();
    for event in EventReader::new(BufReader::new(File::open(file)?)) {
        match event? {
            XmlEvent::StartElement {
                name, attributes, ..
            } if name.local_name == "property" => {
                let parent = parents.last().map_or("", |p| p.path.as_str());
                let path = format!("{parent}/{}", attribute(&attributes, "name")?);
                let kind = attribute(&attributes, "type")?;
                let values = match kind {
                    "array" | "empty" => Vec::new(),
                    _ => vec![(kind.to_owned(), attribute(&attributes, "value")?.to_owned())],
                };
                parents.push(Property {
                    path,
                    kind: kind.to_owned(),
                    values,
                });
            }
            XmlEvent::StartElement {
                name, attributes, ..
            } if name.local_name == "value" => {
                let Some(prop) = parents.last_mut().filter(|p| p.kind == "array") else {
                    return fail("Unexpected value outside a Thunar array");
                };
                prop.values.push((
                    attribute(&attributes, "type")?.into(),
                    attribute(&attributes, "value")?.into(),
                ));
            }
            XmlEvent::EndElement { name } if name.local_name == "property" => {
                properties.push(parents.pop().ok_or("Unexpected end of Thunar property")?);
            }
            _ => {}
        }
    }
    for prop in properties.into_iter().filter(|p| !p.values.is_empty()) {
        let mut args = vec![
            "-c".into(),
            "thunar".into(),
            "-p".into(),
            prop.path,
            "-n".into(),
        ];
        if prop.kind == "array" {
            args.push("--force-array".into());
        }
        for (kind, value) in prop.values {
            args.extend(["-t".into(), kind, "-s".into(), value]);
        }
        system.run("xfconf-query", &args, None)?;
    }
    Ok(())
}
