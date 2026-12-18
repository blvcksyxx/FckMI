use quick_xml::{events::Event, Reader};
use std::collections::BTreeMap;
use thiserror::Error;

const MAX_XML_BYTES: usize = 4 * 1024 * 1024;
const MAX_OPERATIONS: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawProgramEntry {
    pub label: String,
    pub filename: Option<String>,
    pub physical_partition: u8,
    pub start_sector: u64,
    pub sector_count: u64,
    pub sector_size: u32,
    pub file_sector_offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchEntry {
    pub filename: String,
    pub physical_partition: u8,
    pub start_sector: u64,
    pub byte_offset: u64,
    pub size_bytes: u64,
    pub value: String,
    pub sector_size: u32,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum XmlError {
    #[error("XML document exceeds the 4 MiB validation limit")]
    TooLarge,
    #[error("XML document is malformed: {0}")]
    Malformed(String),
    #[error("XML contains unsupported DTD or entity declarations")]
    DtdForbidden,
    #[error("XML contains an unsupported operation element: {0}")]
    UnsupportedElement(String),
    #[error("XML contains no operations")]
    Empty,
    #[error("XML operation limit exceeded")]
    TooManyOperations,
    #[error("invalid {0} attribute")]
    InvalidAttribute(&'static str),
    #[error("partition range overflows the supported sector range")]
    RangeOverflow,
    #[error("rawprogram operations overlap on the same physical partition")]
    OverlappingOperations,
}

pub fn validate_rawprogram_xml(xml: &str) -> Result<Vec<RawProgramEntry>, XmlError> {
    let mut entries = Vec::new();
    parse_operations(xml, "program", |attributes| {
        let label = required(attributes, "label")?.to_owned();
        if !valid_partition_name(&label) {
            return Err(XmlError::InvalidAttribute("label"));
        }
        let filename = attributes.get("filename").filter(|value| !value.is_empty());
        if let Some(filename) = filename {
            validate_relative_filename(filename)?;
        }
        let physical_partition = parse_u64(attributes, "physical_partition_number")?;
        let start_sector = parse_u64(attributes, "start_sector")?;
        let sector_count = parse_u64(attributes, "num_partition_sectors")?;
        let sector_size = parse_sector_size(attributes)?;
        if sector_count == 0 || start_sector.checked_add(sector_count).is_none() {
            return Err(XmlError::RangeOverflow);
        }
        let file_sector_offset = attributes
            .get("file_sector_offset")
            .map(|_| parse_u64(attributes, "file_sector_offset"))
            .transpose()?
            .unwrap_or(0);
        if physical_partition > u8::MAX as u64 {
            return Err(XmlError::InvalidAttribute("physical_partition_number"));
        }
        entries.push(RawProgramEntry {
            label,
            filename: filename.cloned(),
            physical_partition: physical_partition as u8,
            start_sector,
            sector_count,
            sector_size,
            file_sector_offset,
        });
        Ok(())
    })?;
    entries.sort_by_key(|entry| (entry.physical_partition, entry.start_sector));
    for pair in entries.windows(2) {
        let previous = &pair[0];
        let next = &pair[1];
        if previous.physical_partition == next.physical_partition
            && previous.start_sector + previous.sector_count > next.start_sector
        {
            return Err(XmlError::OverlappingOperations);
        }
    }
    Ok(entries)
}

pub fn validate_patch_xml(xml: &str) -> Result<Vec<PatchEntry>, XmlError> {
    let mut entries = Vec::new();
    parse_operations(xml, "patch", |attributes| {
        let filename = required(attributes, "filename")?.to_owned();
        if filename != "DISK" {
            validate_relative_filename(&filename)?;
        }
        let physical_partition = parse_u64(attributes, "physical_partition_number")?;
        let start_sector = parse_u64(attributes, "start_sector")?;
        let byte_offset = parse_u64(attributes, "byte_offset")?;
        let size_bytes = parse_u64(attributes, "size_in_bytes")?;
        let sector_size = parse_sector_size(attributes)?;
        let value = required(attributes, "value")?.to_owned();
        if physical_partition > u8::MAX as u64 {
            return Err(XmlError::InvalidAttribute("physical_partition_number"));
        }
        if size_bytes == 0
            || start_sector
                .checked_mul(u64::from(sector_size))
                .and_then(|base| base.checked_add(byte_offset))
                .and_then(|offset| offset.checked_add(size_bytes))
                .is_none()
            || value.is_empty()
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'x' || byte == b'X')
        {
            return Err(XmlError::InvalidAttribute("patch range or value"));
        }
        entries.push(PatchEntry {
            filename,
            physical_partition: physical_partition as u8,
            start_sector,
            byte_offset,
            size_bytes,
            value,
            sector_size,
        });
        Ok(())
    })?;
    Ok(entries)
}

fn parse_operations(
    xml: &str,
    operation_name: &str,
    mut operation: impl FnMut(&BTreeMap<String, String>) -> Result<(), XmlError>,
) -> Result<(), XmlError> {
    if xml.len() > MAX_XML_BYTES {
        return Err(XmlError::TooLarge);
    }
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut count = 0usize;
    let mut stack: Vec<String> = Vec::new();
    let mut root_seen = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = element.local_name().as_ref().to_ascii_lowercase();
                if matches!(name.as_str(), "data" | "root") && stack.is_empty() && !root_seen {
                    root_seen = true;
                    stack.push(name);
                } else if name == operation_name
                    && stack.len() == 1
                    && matches!(stack[0].as_str(), "data" | "root")
                {
                    if count >= MAX_OPERATIONS {
                        return Err(XmlError::TooManyOperations);
                    }
                    let attributes = decode_attributes(&element)?;
                    operation(&attributes)?;
                    count += 1;
                    stack.push(name);
                } else {
                    return Err(XmlError::UnsupportedElement(name));
                }
            }
            Ok(Event::Empty(element)) => {
                let name = element.local_name().as_ref().to_ascii_lowercase();
                if matches!(name.as_str(), "data" | "root") && stack.is_empty() && !root_seen {
                    root_seen = true;
                } else if name == operation_name
                    && stack.len() == 1
                    && matches!(stack[0].as_str(), "data" | "root")
                {
                    if count >= MAX_OPERATIONS {
                        return Err(XmlError::TooManyOperations);
                    }
                    let attributes = decode_attributes(&element)?;
                    operation(&attributes)?;
                    count += 1;
                } else {
                    return Err(XmlError::UnsupportedElement(name));
                }
            }
            Ok(Event::End(element)) => {
                let name = element.local_name().as_ref().to_ascii_lowercase();
                if stack.pop().as_deref() != Some(name.as_str()) {
                    return Err(XmlError::Malformed("mismatched closing element".into()));
                }
            }
            Ok(Event::DocType(_)) => return Err(XmlError::DtdForbidden),
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(error) => return Err(XmlError::Malformed(error.to_string())),
        }
    }
    if !stack.is_empty() {
        Err(XmlError::Malformed("unclosed element".into()))
    } else if !root_seen {
        Err(XmlError::Malformed("missing XML root element".into()))
    } else if count == 0 {
        Err(XmlError::Empty)
    } else {
        Ok(())
    }
}

fn decode_attributes(
    element: &quick_xml::events::BytesStart<'_>,
) -> Result<BTreeMap<String, String>, XmlError> {
    let mut attributes = BTreeMap::new();
    for attribute in element.attributes().with_checks(true) {
        let attribute = attribute.map_err(|error| XmlError::Malformed(error.to_string()))?;
        let key = attribute.key.local_name().as_ref().to_ascii_lowercase();
        let value = attribute
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|error| XmlError::Malformed(error.to_string()))?
            .into_owned();
        if attributes.insert(key.clone(), value).is_some() {
            return Err(XmlError::InvalidAttribute("duplicate"));
        }
    }
    Ok(attributes)
}

fn required<'a>(
    attributes: &'a BTreeMap<String, String>,
    name: &'static str,
) -> Result<&'a str, XmlError> {
    attributes
        .get(name)
        .map(String::as_str)
        .filter(|value| !value.is_empty())
        .ok_or(XmlError::InvalidAttribute(name))
}

fn parse_u64(attributes: &BTreeMap<String, String>, name: &'static str) -> Result<u64, XmlError> {
    required(attributes, name)?
        .parse()
        .map_err(|_| XmlError::InvalidAttribute(name))
}

fn parse_sector_size(attributes: &BTreeMap<String, String>) -> Result<u32, XmlError> {
    let size = parse_u64(attributes, "sector_size_in_bytes")?;
    if size != 512 && size != 4096 {
        return Err(XmlError::InvalidAttribute("SECTOR_SIZE_IN_BYTES"));
    }
    Ok(size as u32)
}

fn validate_relative_filename(filename: &str) -> Result<(), XmlError> {
    if filename.is_empty()
        || filename.contains('\\')
        || filename.contains(':')
        || std::path::Path::new(filename).is_absolute()
        || std::path::Path::new(filename)
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err(XmlError::InvalidAttribute("filename"));
    }
    Ok(())
}

fn valid_partition_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_rawprogram_ranges_and_paths() {
        let xml = r#"<data><program SECTOR_SIZE_IN_BYTES="512" filename="images/boot.img" label="boot" num_partition_sectors="131072" physical_partition_number="0" start_sector="8192" /></data>"#;
        let entries = validate_rawprogram_xml(xml).unwrap();
        assert_eq!(entries[0].label, "boot");
        assert_eq!(entries[0].start_sector, 8192);
        assert!(matches!(
            validate_rawprogram_xml(&xml.replace("images/boot.img", "../boot.img")),
            Err(XmlError::InvalidAttribute("filename"))
        ));
        assert!(matches!(
            validate_rawprogram_xml(&xml.replace(
                "start_sector=\"8192\"",
                "start_sector=\"18446744073709551615\""
            )),
            Err(XmlError::RangeOverflow)
        ));
        assert!(matches!(
            validate_rawprogram_xml(&xml.replace(" />", "></data>")),
            Err(XmlError::Malformed(_))
        ));
    }

    #[test]
    fn validates_patch_fields_and_rejects_entities() {
        let xml = r#"<data><patch SECTOR_SIZE_IN_BYTES="512" byte_offset="0" filename="DISK" physical_partition_number="0" size_in_bytes="4" start_sector="32" value="0x1234" /></data>"#;
        let entries = validate_patch_xml(xml).unwrap();
        assert_eq!(entries[0].size_bytes, 4);
        assert!(matches!(
            validate_patch_xml("<!DOCTYPE data [<!ENTITY x 'x'>]><data><patch/></data>"),
            Err(XmlError::DtdForbidden)
        ));
    }

    #[test]
    fn rejects_wrong_operation_type_and_empty_document() {
        assert!(matches!(
            validate_rawprogram_xml("<data><patch/></data>"),
            Err(XmlError::UnsupportedElement(_))
        ));
        assert!(matches!(
            validate_rawprogram_xml("<data/>"),
            Err(XmlError::Empty)
        ));
    }

    #[test]
    fn rejects_overlapping_rawprogram_entries_on_same_lun() {
        let xml = r#"<data><program SECTOR_SIZE_IN_BYTES="512" filename="boot.img" label="boot" num_partition_sectors="64" physical_partition_number="0" start_sector="4096" /><program SECTOR_SIZE_IN_BYTES="512" filename="system.img" label="system" num_partition_sectors="128" physical_partition_number="0" start_sector="4128" /></data>"#;
        assert!(matches!(
            validate_rawprogram_xml(xml),
            Err(XmlError::OverlappingOperations)
        ));
    }
}
