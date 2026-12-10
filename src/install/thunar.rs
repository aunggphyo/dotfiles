use crate::common::{Result, fail};
use crate::install::System;
use std::{fs::File, io::BufReader, path::Path};
use xml::{
    attribute::OwnedAttribute,
    reader::{EventReader, XmlEvent},
};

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
