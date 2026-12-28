//! Load, schema-validate and semantically validate the instance config.
//!
//! Ported from otti-platform `platform/render/render_schema.py` (Apache-2.0):
//! same normalized documents, same accept/reject behavior, same messages.

use crate::constant as keys;
use crate::error::{ConfigError, fail};
use serde::Deserialize;
use serde::de::{Error as DeError, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};

/// JSON Schema document for `instance.yaml`, compiled into the binary.
const SCHEMA_INSTANCE_JSON: &str = include_str!("../schema/instance.schema.json");
/// JSON Schema document for `hosts.yaml`, compiled into the binary.
const SCHEMA_HOSTS_JSON: &str = include_str!("../schema/hosts.schema.json");
/// JSON Schema document for `routes.yaml`, compiled into the binary.
const SCHEMA_ROUTES_JSON: &str = include_str!("../schema/routes.schema.json");
/// JSON Schema document for `probes.yaml`, compiled into the binary.
const SCHEMA_PROBES_JSON: &str = include_str!("../schema/probes.schema.json");
/// JSON Schema document for one workload document, compiled into the binary.
const SCHEMA_WORKLOAD_JSON: &str = include_str!("../schema/workload.schema.json");

/// Validated instance configuration, normalized like the Python engine's.
pub struct Config {
    /// The normalized `instance.yaml` document.
    pub instance: Value,
    /// Normalized host documents in file order.
    pub hosts: Vec<Value>,
    /// Host documents by id.
    pub hosts_by_id: BTreeMap<String, Value>,
    /// The normalized `routes.yaml` document, or `None` when absent.
    pub routes: Option<Value>,
    /// Normalized probe documents.
    pub probes: Vec<Value>,
    /// Normalized workload documents by project.
    pub workloads: BTreeMap<String, Value>,
    /// Resolved blueprint overlay directories, in configured order.
    pub blueprint_directories: Vec<PathBuf>,
}

/// One parsed YAML value, kept apart from JSON so duplicate keys are caught
/// while parsing, before any type conversion can collapse them.
#[derive(Debug, Clone, PartialEq)]
enum YamlValue {
    /// YAML null (`~`, empty scalar).
    Null,
    /// YAML boolean.
    Bool(bool),
    /// YAML signed integer.
    Int(i64),
    /// YAML unsigned integer.
    UInt(u64),
    /// YAML floating point number.
    Float(f64),
    /// YAML string or plain scalar.
    Str(String),
    /// YAML sequence.
    Seq(Vec<YamlValue>),
    /// YAML mapping in document order.
    Map(Vec<(YamlValue, YamlValue)>),
}

impl YamlValue {
    /// Converts this value to JSON, rejecting non-string mapping keys and
    /// non-finite floats, which JSON cannot represent.
    fn convert_to_json(&self) -> Result<Value, String> {
        match self {
            YamlValue::Null => Ok(Value::Null),
            YamlValue::Bool(value) => Ok(Value::Bool(*value)),
            YamlValue::Int(value) => Ok(Value::from(*value)),
            YamlValue::UInt(value) => Ok(Value::from(*value)),
            YamlValue::Float(value) => serde_json::Number::from_f64(*value)
                .map(Value::Number)
                .ok_or_else(|| "non-finite number".to_string()),
            YamlValue::Str(value) => Ok(Value::String(value.clone())),
            YamlValue::Seq(items) => items
                .iter()
                .map(YamlValue::convert_to_json)
                .collect::<Result<Vec<Value>, String>>()
                .map(Value::Array),
            YamlValue::Map(entries) => {
                let mut object = Map::new();
                for (key, value) in entries {
                    let key = match key {
                        YamlValue::Str(text) => text.clone(),
                        other => {
                            return Err(format!(
                                "mapping key is not a string: {:?}",
                                other.convert_to_json().unwrap_or(Value::Null)
                            ));
                        }
                    };
                    object.insert(key, value.convert_to_json()?);
                }
                Ok(Value::Object(object))
            }
        }
    }

    /// Renders this value as the stable key used for duplicate detection.
    fn duplicate_key_repr(&self) -> String {
        match self {
            YamlValue::Str(value) => format!("str:{value}"),
            other => format!("json:{}", other.convert_to_json().unwrap_or(Value::Null)),
        }
    }
}

impl<'de> Deserialize<'de> for YamlValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct YamlVisitor;

        impl<'de> Visitor<'de> for YamlVisitor {
            type Value = YamlValue;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("any YAML value")
            }

            fn visit_bool<E: DeError>(self, value: bool) -> Result<YamlValue, E> {
                Ok(YamlValue::Bool(value))
            }

            fn visit_i64<E: DeError>(self, value: i64) -> Result<YamlValue, E> {
                Ok(YamlValue::Int(value))
            }

            fn visit_u64<E: DeError>(self, value: u64) -> Result<YamlValue, E> {
                Ok(YamlValue::UInt(value))
            }

            fn visit_f64<E: DeError>(self, value: f64) -> Result<YamlValue, E> {
                Ok(YamlValue::Float(value))
            }

            fn visit_str<E: DeError>(self, value: &str) -> Result<YamlValue, E> {
                Ok(YamlValue::Str(value.to_string()))
            }

            fn visit_string<E: DeError>(self, value: String) -> Result<YamlValue, E> {
                Ok(YamlValue::Str(value))
            }

            fn visit_none<E: DeError>(self) -> Result<YamlValue, E> {
                Ok(YamlValue::Null)
            }

            fn visit_unit<E: DeError>(self) -> Result<YamlValue, E> {
                Ok(YamlValue::Null)
            }

            fn visit_some<D2>(self, deserializer: D2) -> Result<YamlValue, D2::Error>
            where
                D2: serde::Deserializer<'de>,
            {
                YamlValue::deserialize(deserializer)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<YamlValue, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(YamlValue::Seq(items))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<YamlValue, A::Error> {
                let mut entries: Vec<(YamlValue, YamlValue)> = Vec::new();
                let mut seen: HashSet<String> = HashSet::new();
                while let Some((key, value)) = map.next_entry::<YamlValue, YamlValue>()? {
                    let repr = key.duplicate_key_repr();
                    if !seen.insert(repr) {
                        return Err(DeError::custom(format!(
                            "duplicate key {}",
                            key.convert_to_json().unwrap_or(Value::Null)
                        )));
                    }
                    entries.push((key, value));
                }
                Ok(YamlValue::Map(entries))
            }
        }

        deserializer.deserialize_any(YamlVisitor)
    }
}

/// Builds the compiled JSON Schema validator for one schema name.
fn build_validator(schema_name: &str) -> Result<jsonschema::Validator, ConfigError> {
    let text = match schema_name {
        keys::SCHEMA_INSTANCE => SCHEMA_INSTANCE_JSON,
        keys::SCHEMA_HOSTS => SCHEMA_HOSTS_JSON,
        keys::SCHEMA_ROUTES => SCHEMA_ROUTES_JSON,
        keys::SCHEMA_PROBES => SCHEMA_PROBES_JSON,
        keys::SCHEMA_WORKLOAD => SCHEMA_WORKLOAD_JSON,
        other => return Err(fail(format!("unknown schema `{other}`"))),
    };
    let document: Value = serde_json::from_str(text)
        .map_err(|error| fail(format!("embedded schema {schema_name}: {error}")))?;
    // Format checks stay on, matching the Python engine's FormatChecker
    // (schemas use `format: ipv4`, which the semantic pass must not see).
    jsonschema::draft202012::options()
        .should_validate_formats(true)
        .build(&document)
        .map_err(|error| fail(format!("embedded schema {schema_name}: {error}")))
}

/// Returns the cached validator for one schema name.
fn schema_validator(
    schema_name: &str,
) -> Result<std::sync::Arc<jsonschema::Validator>, ConfigError> {
    static VALIDATORS: OnceLock<Mutex<BTreeMap<String, std::sync::Arc<jsonschema::Validator>>>> =
        OnceLock::new();
    let cache = VALIDATORS.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut guard = cache.lock().expect("schema cache lock");
    if let Some(validator) = guard.get(schema_name) {
        return Ok(validator.clone());
    }
    let validator = std::sync::Arc::new(build_validator(schema_name)?);
    guard.insert(schema_name.to_string(), validator.clone());
    Ok(validator)
}

/// Renders one JSON path segment in Python's `$` format.
fn format_json_path(parts: &[Value]) -> String {
    let mut rendered = "$".to_string();
    for part in parts {
        match part {
            Value::Number(number) => {
                rendered.push_str(&format!("[{number}]"));
            }
            Value::String(text) => {
                rendered.push('.');
                rendered.push_str(text);
            }
            other => {
                rendered.push_str(&format!(".{other}"));
            }
        }
    }
    rendered
}

/// Converts Rust-crate quoted values in one schema message to Python repr style.
///
/// The Rust crate double-quotes values (escaping inner double quotes);
/// Python's jsonschema uses repr(), which single-quotes and escapes single
/// quotes and backslashes instead. A blind quote swap corrupts values that
/// contain a double quote, so quoted spans are re-quoted properly.
fn convert_schema_message(message: &str) -> String {
    let mut converted = String::with_capacity(message.len());
    let mut characters = message.chars();
    while let Some(character) = characters.next() {
        if character != '"' {
            converted.push(character);
            continue;
        }
        let mut content = String::new();
        while let Some(escaped) = characters.next() {
            match escaped {
                '"' => break,
                '\\' => match characters.next() {
                    Some('"') => content.push('"'),
                    Some('\\') => content.push('\\'),
                    Some(other) => {
                        content.push('\\');
                        content.push(other);
                    }
                    None => content.push('\\'),
                },
                other => content.push(other),
            }
        }
        // Python repr() picks double quotes when the value has a single
        // quote and no double quote; otherwise it single-quotes.
        let quote = if content.contains('\'') && !content.contains('"') {
            '"'
        } else {
            '\''
        };
        converted.push(quote);
        for content_character in content.chars() {
            if content_character == '\\' || content_character == quote {
                converted.push('\\');
            }
            converted.push(content_character);
        }
        converted.push(quote);
    }
    converted
}

/// Converts one JSON pointer (`/hosts/0/id`) to Python's `$` path format.
fn format_json_pointer(pointer: &str) -> String {
    let mut rendered = "$".to_string();
    for segment in pointer.split('/').skip(1) {
        let segment = segment.replace("~1", "/").replace("~0", "~");
        if segment.parse::<usize>().is_ok() {
            rendered.push_str(&format!("[{segment}]"));
        } else {
            rendered.push('.');
            rendered.push_str(&segment);
        }
    }
    rendered
}

/// Returns true when the string carries a control character.
fn has_control_character(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_control() || ('\u{7f}'..='\u{9f}').contains(&character))
}

/// Rejects control characters in every string scalar and mapping key.
fn check_string_scalars(
    value: &Value,
    path: &Path,
    parts: &mut Vec<Value>,
) -> Result<(), ConfigError> {
    match value {
        Value::String(text) => {
            if has_control_character(text) {
                return Err(fail(format!(
                    "{}: {}: control character in string",
                    path.display(),
                    format_json_path(parts)
                )));
            }
            Ok(())
        }
        Value::Object(object) => {
            for (key, item) in object {
                if has_control_character(key) {
                    return Err(fail(format!(
                        "{}: {}: control character in mapping key",
                        path.display(),
                        format_json_path(parts)
                    )));
                }
                parts.push(Value::String(key.clone()));
                let result = check_string_scalars(item, path, parts);
                parts.pop();
                result?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                parts.push(Value::from(index));
                let result = check_string_scalars(item, path, parts);
                parts.pop();
                result?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Loads one YAML mapping and validates it against its JSON Schema.
fn load_checked_document(path: &Path, schema_name: &str) -> Result<Value, ConfigError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| fail(format!("{}: {error}", path.display())))?;
    let parsed: YamlValue = serde_yaml::from_str(&text)
        .map_err(|error| fail(format!("{}: {error}", path.display())))?;
    let document = parsed
        .convert_to_json()
        .map_err(|error| fail(format!("{}: {error}", path.display())))?;
    if !document.is_object() {
        return Err(fail(format!("{}: expected a mapping", path.display())));
    }
    check_string_scalars(&document, path, &mut Vec::new())?;
    let validator = schema_validator(schema_name)?;
    let mut errors: Vec<(String, String)> = validator
        .iter_errors(&document)
        .map(|error| {
            (
                format_json_pointer(error.instance_path.as_str()),
                convert_schema_message(&error.to_string()),
            )
        })
        .collect();
    errors.sort();
    if !errors.is_empty() {
        let lines: Vec<String> = errors
            .iter()
            .map(|(json_path, message)| format!("{}: {json_path}: {message}", path.display()))
            .collect();
        return Err(fail(lines.join("\n")));
    }
    Ok(document)
}

/// Records one unique identifier or reports its duplicate.
fn require_unique(
    seen: &mut HashSet<String>,
    value: &str,
    path: &str,
    label: &str,
) -> Result<(), ConfigError> {
    if !seen.insert(value.to_string()) {
        return Err(fail(format!("{path}: duplicate {label} `{value}`")));
    }
    Ok(())
}

/// Returns the object map of one value, or an error naming the context.
fn get_object<'a>(value: &'a Value, context: &str) -> Result<&'a Map<String, Value>, ConfigError> {
    value
        .as_object()
        .ok_or_else(|| fail(format!("{context}: expected a mapping")))
}

/// Returns the mutable object map of one value, or an error naming the context.
fn get_object_mut<'a>(
    value: &'a mut Value,
    context: &str,
) -> Result<&'a mut Map<String, Value>, ConfigError> {
    value
        .as_object_mut()
        .ok_or_else(|| fail(format!("{context}: expected a mapping")))
}

/// Returns one required field of a mapping.
fn get_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<&'a Value, ConfigError> {
    object
        .get(key)
        .ok_or_else(|| fail(format!("{context}: missing field `{key}`")))
}

/// Returns one required field as an object.
fn get_object_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<&'a Map<String, Value>, ConfigError> {
    get_object(get_field(object, key, context)?, context)
}

/// Returns one required field as text.
fn get_string_field(
    object: &Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<String, ConfigError> {
    get_field(object, key, context)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| fail(format!("{context}: field `{key}` must be a string")))
}

/// Returns one optional field as text.
fn get_optional_string_field(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_string)
}

/// Returns one required field as a list.
fn get_array_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<&'a Vec<Value>, ConfigError> {
    get_field(object, key, context)?
        .as_array()
        .ok_or_else(|| fail(format!("{context}: field `{key}` must be a list")))
}

/// Returns one field as a list, empty when absent.
fn get_optional_array_field<'a>(object: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Parses one strict IPv4 CIDR into its masked network address and mask.
fn parse_ipv4_network(text: &str) -> Option<(u32, u32)> {
    let (address, prefix) = text.split_once('/')?;
    let address: Ipv4Addr = Ipv4Addr::from_str(address).ok()?;
    let prefix: u32 = prefix.parse().ok()?;
    if prefix > 32 {
        return None;
    }
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    let network = u32::from(address);
    if network & !mask != 0 {
        return None;
    }
    Some((network, mask))
}

/// Returns true when an IPv4 address sits inside one masked network.
fn ipv4_in_network(address: u32, network: (u32, u32)) -> bool {
    address & network.1 == network.0
}

/// Canonical text form of one parsed IPv4 network, `address/prefix`.
fn format_ipv4_network(network: (u32, u32)) -> String {
    let prefix = network.1.count_ones();
    format!("{}/{}", Ipv4Addr::from(network.0), prefix)
}

/// Parses `instance.yaml`; networks become canonical CIDR strings again, and
/// `public_domain` falls back to `zone` like the Python engine.
fn parse_instance(config_directory: &Path) -> Result<Value, ConfigError> {
    let path = config_directory.join(keys::INSTANCE_FILE);
    let mut document = load_checked_document(&path, keys::SCHEMA_INSTANCE)?;
    let object = get_object_mut(&mut document, &path.display().to_string())?;
    if let Some(networks) = object.get_mut(keys::NETWORKS_KEY) {
        let networks_object = get_object_mut(networks, "instance networks")?;
        for key in [keys::LAN_KEY, keys::MESH_KEY] {
            if let Some(raw) = networks_object.get(key).cloned() {
                let text = raw.as_str().unwrap_or_default();
                let parsed = parse_ipv4_network(text).ok_or_else(|| {
                    fail(format!(
                        "{}: $.networks.{key}: invalid IPv4 CIDR `{text}`",
                        path.display()
                    ))
                })?;
                networks_object.insert(key.to_string(), Value::String(format_ipv4_network(parsed)));
            }
        }
    }
    if object.contains_key(keys::ZONE_KEY) && !object.contains_key(keys::PUBLIC_DOMAIN_KEY) {
        let zone = object.get(keys::ZONE_KEY).cloned().unwrap_or(Value::Null);
        object.insert(keys::PUBLIC_DOMAIN_KEY.to_string(), zone);
    }
    Ok(document)
}

/// Returns the parsed networks of a normalized instance document.
fn get_instance_networks(instance: &Value) -> BTreeMap<String, (u32, u32)> {
    let mut networks = BTreeMap::new();
    if let Some(object) = instance.as_object()
        && let Some(networks_object) = object.get(keys::NETWORKS_KEY).and_then(Value::as_object)
    {
        for (key, value) in networks_object {
            if let Some(text) = value.as_str()
                && let Some(parsed) = parse_ipv4_network(text)
            {
                networks.insert(key.clone(), parsed);
            }
        }
    }
    networks
}

/// Normalizes one validated host inventory block.
fn parse_inventory(raw: &Value, context: &str) -> Result<Value, ConfigError> {
    let raw_object = get_object(raw, context)?;
    let mut transport = get_object_field(raw_object, "transport", context)?.clone();
    if let Some(address) = transport.get("address").and_then(Value::as_str) {
        let canonical = IpAddr::from_str(address)
            .map(|parsed| parsed.to_string())
            .unwrap_or_else(|_| address.to_string());
        transport.insert("address".to_string(), Value::String(canonical));
    }
    let mut normalized = Map::new();
    normalized.insert(
        "metadata".to_string(),
        get_object_field(raw_object, "metadata", context)?
            .clone()
            .into(),
    );
    normalized.insert(
        "ttl_seconds".to_string(),
        raw_object
            .get("ttl_seconds")
            .cloned()
            .unwrap_or(Value::Null),
    );
    normalized.insert(
        "mac_address".to_string(),
        raw_object
            .get("mac_address")
            .cloned()
            .unwrap_or(Value::Null),
    );
    normalized.insert("transport".to_string(), Value::Object(transport));
    Ok(Value::Object(normalized))
}

/// Normalizes one validated host `otti` block.
fn parse_otti(raw: Option<&Value>, context: &str) -> Result<Option<Value>, ConfigError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let raw_object = get_object(raw, context)?;
    if raw_object.contains_key("inventory") {
        let inventory_value = get_field(raw_object, "inventory", context)?;
        let normalized = parse_inventory(inventory_value, context)?
            .as_object()
            .expect("inventory object")
            .clone();
        let mut with_kind = Map::new();
        with_kind.insert("kind".to_string(), Value::String("inventory".to_string()));
        with_kind.extend(normalized);
        return Ok(Some(Value::Object(with_kind)));
    }
    let mut native_services = Vec::new();
    for service in get_optional_array_field(raw_object, "native_services") {
        let mut service_object = get_object(service, context)?.clone();
        let route = service_object
            .get("route")
            .and_then(Value::as_str)
            .map(str::trim)
            .map(str::to_string);
        service_object.insert(
            "labels".to_string(),
            service_object
                .get("labels")
                .and_then(Value::as_object)
                .cloned()
                .map(Value::Object)
                .unwrap_or_else(|| Value::Object(Map::new())),
        );
        service_object.insert(
            "route".to_string(),
            route.map(Value::String).unwrap_or(Value::Null),
        );
        service_object.insert(
            "metadata".to_string(),
            get_object_field(&service_object.clone(), "metadata", context)
                .map(|metadata| Value::Object(metadata.clone()))
                .unwrap_or_else(|_| Value::Object(Map::new())),
        );
        native_services.push(Value::Object(service_object));
    }
    let mut agent = raw_object.clone();
    agent.insert("kind".to_string(), Value::String("agent".to_string()));
    agent
        .entry("designation".to_string())
        .or_insert_with(|| Value::String("host".to_string()));
    agent
        .entry("access_scope".to_string())
        .or_insert_with(|| Value::String("private".to_string()));
    agent.insert(
        "labels".to_string(),
        raw_object
            .get("labels")
            .and_then(Value::as_object)
            .cloned()
            .map(Value::Object)
            .unwrap_or_else(|| Value::Object(Map::new())),
    );
    agent.insert(
        "grafana".to_string(),
        raw_object.get("grafana").cloned().unwrap_or(Value::Null),
    );
    agent.insert(
        "collectors".to_string(),
        Value::Array(get_optional_array_field(raw_object, "collectors").to_vec()),
    );
    agent.insert("native_services".to_string(), Value::Array(native_services));
    Ok(Some(Value::Object(agent)))
}

/// Derives `lan_url`/`mesh_url` metadata from native service endpoints.
fn derive_native_service_endpoints(
    host_id: &str,
    addresses: &Map<String, Value>,
    raw_otti: Option<&Value>,
    otti: Option<&mut Value>,
    index: usize,
    path: &Path,
) -> Result<(), ConfigError> {
    let Some(otti) = otti else {
        return Ok(());
    };
    if otti.get("kind").and_then(Value::as_str) != Some("agent") {
        return Ok(());
    }
    let raw_services: Vec<Value> = raw_otti
        .and_then(Value::as_object)
        .map(|raw_object| get_optional_array_field(raw_object, "native_services").to_vec())
        .unwrap_or_default();
    let services = otti
        .get_mut("native_services")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| fail("otti native_services must be a list"))?;
    for (service_index, service) in services.iter_mut().enumerate() {
        let raw_service = &raw_services[service_index];
        let service_name = service
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        for (address_key, endpoint_key, url_key) in [
            (keys::LAN_KEY, "lan_endpoint", "lan_url"),
            (keys::MESH_KEY, "mesh_endpoint", "mesh_url"),
        ] {
            let Some(endpoint) = raw_service.get(endpoint_key) else {
                continue;
            };
            let endpoint_object = get_object(endpoint, "native service endpoint")?;
            let metadata = service
                .get_mut("metadata")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| fail("native service metadata must be a mapping"))?;
            if metadata.contains_key(url_key) {
                return Err(fail(format!(
                    "{}: $.hosts[{index}].otti.native_services[{service_index}]: \
                     native service `{service_name}` sets both `{endpoint_key}` \
                     and metadata.{url_key}",
                    path.display()
                )));
            }
            let Some(address) = addresses.get(address_key).and_then(Value::as_str) else {
                return Err(fail(format!(
                    "{}: $.hosts[{index}].otti.native_services[{service_index}].\
                     {endpoint_key}: host `{host_id}` has no {address_key} address",
                    path.display()
                )));
            };
            let scheme = endpoint_object
                .get("scheme")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let mut url = format!("{scheme}://{address}");
            if let Some(port) = endpoint_object.get("port")
                && !port.is_null()
            {
                url.push_str(&format!(":{port}"));
            }
            if let Some(path_value) = endpoint_object.get("path").and_then(Value::as_str) {
                url.push_str(path_value);
            }
            metadata.insert(url_key.to_string(), Value::String(url));
        }
    }
    Ok(())
}

/// Loads, validates and normalizes `hosts.yaml`.
fn parse_hosts(
    config_directory: &Path,
    networks: &BTreeMap<String, (u32, u32)>,
) -> Result<(Vec<Value>, BTreeMap<String, Value>), ConfigError> {
    let path = config_directory.join(keys::HOSTS_FILE);
    let document = load_checked_document(&path, keys::SCHEMA_HOSTS)?;
    let document_object = get_object(&document, "hosts document")?;
    let mut hosts: Vec<Value> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_aliases: HashSet<String> = HashSet::new();
    for (index, raw) in get_array_field(document_object, keys::HOSTS_KEY, "hosts document")?
        .iter()
        .enumerate()
    {
        let context = format!("{}: $.hosts[{index}]", path.display());
        let raw_object = get_object(raw, &context)?;
        let host_id = get_string_field(raw_object, "id", &context)?;
        require_unique(&mut seen_ids, &host_id, &format!("{context}.id"), "host id")?;
        let alias = get_optional_string_field(raw_object, "alias");
        if let Some(alias_text) = &alias {
            require_unique(
                &mut seen_aliases,
                alias_text,
                &format!("{context}.alias"),
                "host alias",
            )?;
        }
        let mut addresses = Map::new();
        for key in keys::ADDRESS_KEYS {
            let Some(raw_address) = raw_object.get(key) else {
                continue;
            };
            let address_text = raw_address.as_str().unwrap_or_default();
            let parsed: Ipv4Addr = Ipv4Addr::from_str(address_text).map_err(|_| {
                fail(format!(
                    "{context}.{key}: invalid IPv4 address `{address_text}`"
                ))
            })?;
            let address_number = u32::from(parsed);
            if key == keys::MESH_KEY && !networks.contains_key(keys::MESH_KEY) {
                return Err(fail(format!(
                    "{context}.{key}: host `{host_id}` sets mesh address \
                     but instance.yaml has no networks.mesh"
                )));
            }
            if let Some(network) = networks.get(key)
                && !ipv4_in_network(address_number, *network)
            {
                return Err(fail(format!(
                    "{context}.{key}: `{parsed}` is outside networks.{key} `{}`",
                    format_ipv4_network(*network)
                )));
            }
            addresses.insert(key.to_string(), Value::String(parsed.to_string()));
        }
        let mut ssh_value = Value::Null;
        if let Some(raw_ssh) = raw_object.get("ssh")
            && !raw_ssh.is_null()
        {
            let mut ssh_object = get_object(raw_ssh, &context)?.clone();
            let ssh_alias = ssh_object
                .get("alias")
                .cloned()
                .unwrap_or_else(|| match &alias {
                    Some(text) => Value::String(text.clone()),
                    None => Value::Null,
                });
            ssh_object.insert("alias".to_string(), ssh_alias);
            ssh_object.insert(
                "identity_file".to_string(),
                ssh_object
                    .get("identity_file")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            ssh_value = Value::Object(ssh_object);
        }
        let deploy_value = raw_object
            .get("deploy")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(Value::Null);
        let mut otti_value = parse_otti(raw_object.get("otti"), &context)?;
        derive_native_service_endpoints(
            &host_id,
            &addresses,
            raw_object.get("otti"),
            otti_value.as_mut(),
            index,
            &path,
        )?;
        if let Some(otti) = &otti_value
            && otti.get("kind").and_then(Value::as_str) == Some("agent")
        {
            let mut names: HashSet<String> = HashSet::new();
            for service in otti
                .get("native_services")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[])
            {
                let name = service
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if !names.insert(name.clone()) {
                    return Err(fail(format!(
                        "{context}.otti: host `{host_id}`: \
                             duplicate native service `{name}`"
                    )));
                }
            }
        }
        let monitoring_value = raw_object
            .get("monitoring")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(Value::Null);
        if let Some(monitoring) = monitoring_value.as_object()
            && monitoring
                .get("node_exporter_job_host")
                .is_some_and(|value| !value.is_null())
            && !addresses.contains_key(keys::LAN_KEY)
        {
            return Err(fail(format!(
                "{context}.monitoring.node_exporter_job_host: \
                     host `{host_id}` has no lan address"
            )));
        }
        let mut host = Map::new();
        host.insert("id".to_string(), Value::String(host_id));
        host.insert(
            "alias".to_string(),
            alias.map(Value::String).unwrap_or(Value::Null),
        );
        host.insert(
            "kind".to_string(),
            get_field(raw_object, "kind", &context)?.clone(),
        );
        host.insert(
            "parent".to_string(),
            raw_object.get("parent").cloned().unwrap_or(Value::Null),
        );
        host.insert("addresses".to_string(), Value::Object(addresses));
        host.insert("ssh".to_string(), ssh_value);
        host.insert("deploy".to_string(), deploy_value);
        host.insert("otti".to_string(), otti_value.unwrap_or(Value::Null));
        host.insert("monitoring".to_string(), monitoring_value);
        hosts.push(Value::Object(host));
    }
    let mut hosts_by_id: BTreeMap<String, Value> = BTreeMap::new();
    for host in &hosts {
        hosts_by_id.insert(
            host.get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            host.clone(),
        );
    }
    for (index, host) in hosts.iter().enumerate() {
        if let Some(alias) = host.get("alias").and_then(Value::as_str)
            && hosts_by_id.contains_key(alias)
        {
            return Err(fail(format!(
                "{}: $.hosts[{index}].alias: `{alias}` collides with a host id",
                path.display()
            )));
        }
    }
    let mut seen_ssh_aliases: HashSet<String> = HashSet::new();
    for (index, host) in hosts.iter().enumerate() {
        let Some(ssh) = host.get("ssh").filter(|value| !value.is_null()) else {
            continue;
        };
        let Some(ssh_alias) = ssh.get("alias").and_then(Value::as_str) else {
            continue;
        };
        let ssh_alias = ssh_alias.to_string();
        require_unique(
            &mut seen_ssh_aliases,
            &ssh_alias,
            &format!("{}: $.hosts[{index}].ssh.alias", path.display()),
            "host alias",
        )?;
        let host_id = host.get("id").and_then(Value::as_str).unwrap_or_default();
        if hosts_by_id.contains_key(&ssh_alias) && ssh_alias != host_id {
            return Err(fail(format!(
                "{}: $.hosts[{index}].ssh.alias: `{ssh_alias}` \
                 collides with a host id",
                path.display()
            )));
        }
    }
    Ok((hosts, hosts_by_id))
}

/// Returns true when an image reference names an explicit registry host.
fn image_is_registry_qualified(image: &str) -> bool {
    match image.split_once('/') {
        Some((first, _)) => first.contains('.') || first.contains(':') || first == "localhost",
        None => false,
    }
}

/// The image registry pattern from the Python engine.
const IMAGE_REGISTRY_PATTERN: &str = r"^[A-Za-z0-9.-]+(:[0-9]+)?$";
/// The image repository component pattern from the Python engine.
const IMAGE_REPOSITORY_COMPONENT_PATTERN: &str = r"^[a-z0-9]+([._-][a-z0-9]+)*$";
/// The image tag pattern from the Python engine.
const IMAGE_TAG_PATTERN: &str = r"^[A-Za-z0-9_][A-Za-z0-9._-]{0,127}$";
/// The image digest pattern from the Python engine.
const IMAGE_DIGEST_PATTERN: &str = r"^sha256:[0-9a-f]{64}$";

/// Returns one compiled image pattern by name.
fn image_pattern(pattern: &'static str) -> &'static regex::Regex {
    static REGISTRY: OnceLock<regex::Regex> = OnceLock::new();
    static COMPONENT: OnceLock<regex::Regex> = OnceLock::new();
    static TAG: OnceLock<regex::Regex> = OnceLock::new();
    static DIGEST: OnceLock<regex::Regex> = OnceLock::new();
    let cell = match pattern {
        IMAGE_REGISTRY_PATTERN => &REGISTRY,
        IMAGE_REPOSITORY_COMPONENT_PATTERN => &COMPONENT,
        IMAGE_TAG_PATTERN => &TAG,
        _ => &DIGEST,
    };
    cell.get_or_init(|| regex::Regex::new(pattern).expect("image pattern compiles"))
}

/// Rejects malformed, unpinned or unresolved workload image references.
fn validate_workload_image(
    instance: &Value,
    image: &str,
    path: &Path,
    project: &str,
) -> Result<(), ConfigError> {
    let label = format!(
        "{}: $.image: workload `{project}` image `{image}`",
        path.display()
    );
    let mut reference = image.to_string();
    let mut digest: Option<String> = None;
    if reference.contains('@') {
        if reference.matches('@').count() != 1 {
            return Err(fail(format!("{label} has a malformed digest")));
        }
        let (name_part, digest_part) = reference.split_once('@').expect("one @");
        let name_owned = name_part.to_string();
        let digest_owned = digest_part.to_string();
        reference = name_owned;
        digest = Some(digest_owned);
        if !image_pattern(IMAGE_DIGEST_PATTERN).is_match(digest.as_deref().unwrap_or_default()) {
            return Err(fail(format!(
                "{label} must use a sha256 digest like `@sha256:<64 hex digits>`"
            )));
        }
    }
    let last_slash = reference.rfind('/');
    let colon = reference.rfind(':');
    let mut tag: Option<String> = None;
    let name: String;
    match colon {
        Some(colon_index) if last_slash.is_none_or(|slash| colon_index > slash) => {
            name = reference[..colon_index].to_string();
            let tag_text = &reference[colon_index + 1..];
            if tag_text.is_empty() {
                return Err(fail(format!(
                    "{label} must include an explicit tag; \
                     untagged images are not allowed"
                )));
            }
            if tag_text == "local" {
                return Err(fail(format!(
                    "{label} must not use the `:local` tag; pin a registry image tag"
                )));
            }
            if tag_text == "latest" {
                return Err(fail(format!(
                    "{label} must not use the `:latest` tag; pin a registry image tag"
                )));
            }
            if !image_pattern(IMAGE_TAG_PATTERN).is_match(tag_text) {
                return Err(fail(format!("{label} has invalid tag `{tag_text}`")));
            }
            tag = Some(tag_text.to_string());
        }
        _ => {
            name = reference.clone();
        }
    }
    if digest.is_none() && tag.is_none() {
        return Err(fail(format!(
            "{label} must include an explicit tag; untagged images are not allowed"
        )));
    }
    if name.is_empty() {
        return Err(fail(format!("{label} has an empty repository path")));
    }
    let repository: String = match name.split_once('/') {
        Some((first, rest))
            if first.contains('.') || first.contains(':') || first == "localhost" =>
        {
            if !image_pattern(IMAGE_REGISTRY_PATTERN).is_match(first) {
                return Err(fail(format!("{label} has invalid registry `{first}`")));
            }
            rest.to_string()
        }
        _ => name.clone(),
    };
    if repository.is_empty() {
        return Err(fail(format!("{label} has an empty repository path")));
    }
    for component in repository.split('/') {
        if !image_pattern(IMAGE_REPOSITORY_COMPONENT_PATTERN).is_match(component) {
            return Err(fail(format!(
                "{label} has invalid repository path `{repository}`"
            )));
        }
    }
    let forge_registry = instance
        .get("forge")
        .and_then(Value::as_object)
        .and_then(|forge| forge.get("registry"))
        .is_some_and(|value| !value.is_null());
    if !image_is_registry_qualified(image) && !forge_registry {
        return Err(fail(format!(
            "{label} is not registry-qualified and instance.yaml has no forge.registry"
        )));
    }
    Ok(())
}

/// The workload file name pattern from the Python engine.
const PROJECT_NAME_PATTERN: &str = r"^[a-z0-9][a-z0-9._-]*$";

/// Loads, validates and normalizes `config/workloads/*.yaml`.
fn load_workloads(
    config_directory: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    instance: &Value,
) -> Result<BTreeMap<String, Value>, ConfigError> {
    let directory = config_directory.join(keys::WORKLOADS_DIRECTORY);
    if !directory.is_dir() {
        return Err(fail(format!(
            "{}: missing workloads directory",
            directory.display()
        )));
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&directory)
        .map_err(|error| fail(format!("{}: {error}", directory.display())))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml") && path.is_file())
        .collect();
    paths.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_default()
    });
    if paths.is_empty() {
        return Err(fail(format!(
            "{}: no workload files found",
            directory.display()
        )));
    }
    let project_pattern = regex::Regex::new(PROJECT_NAME_PATTERN).expect("project pattern");
    let mut workloads = BTreeMap::new();
    for path in paths {
        let project = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !project_pattern.is_match(&project) {
            return Err(fail(format!(
                "{}: workload file `{}` must be a lowercase identifier",
                path.display(),
                path.file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default()
            )));
        }
        let mut document = load_checked_document(&path, keys::SCHEMA_WORKLOAD)?;
        let context = path.display().to_string();
        let env_value = document
            .get("env")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        if let Some(env_object) = env_value.as_object()
            && env_object.contains_key("IMAGE")
        {
            return Err(fail(format!(
                "{context}: $.env.IMAGE: workload `{project}` must not set \
                     IMAGE in env; set the top-level `image:` field instead"
            )));
        }
        let image = get_optional_string_field(get_object(&document, &context)?, "image");
        if let Some(image_text) = &image {
            validate_workload_image(instance, image_text, &path, &project)?;
        }
        let document_object = get_object(&document.clone(), &context)?.clone();
        let build_on = get_optional_string_field(&document_object, "build_on");
        let host_field = get_string_field(&document_object, "host", &context)?;
        for (field, host_id) in [
            ("host", Some(host_field.as_str())),
            ("build_on", build_on.as_deref()),
        ] {
            let Some(host_id) = host_id else {
                continue;
            };
            let Some(host) = hosts_by_id.get(host_id) else {
                return Err(fail(format!(
                    "{context}: $.{field}: workload `{project}`.{field} \
                     references unknown host `{host_id}`"
                )));
            };
            if host.get("deploy").is_none_or(Value::is_null) {
                let kind = if field == "host" {
                    "host"
                } else {
                    "build_on host"
                };
                return Err(fail(format!(
                    "{context}: $.{field}: workload `{project}` {kind} \
                     `{host_id}` has no deploy configuration"
                )));
            }
        }
        let scrape_value = match document_object.get("scrape") {
            Some(scrape) if !scrape.is_null() => {
                let scrape_object = get_object(scrape, &context)?;
                let mut normalized = Map::new();
                normalized.insert(
                    "job".to_string(),
                    get_field(scrape_object, "job", &context)?.clone(),
                );
                normalized.insert(
                    "port".to_string(),
                    get_field(scrape_object, "port", &context)?.clone(),
                );
                normalized.insert(
                    "labels".to_string(),
                    scrape_object
                        .get("labels")
                        .and_then(Value::as_object)
                        .cloned()
                        .map(Value::Object)
                        .unwrap_or_else(|| Value::Object(Map::new())),
                );
                Value::Object(normalized)
            }
            _ => Value::Null,
        };
        let object = get_object_mut(&mut document, &context)?;
        object.remove(keys::FORMAT_KEY);
        object.insert(
            "build_on".to_string(),
            build_on.map(Value::String).unwrap_or(Value::Null),
        );
        object.insert(
            "image".to_string(),
            image.map(Value::String).unwrap_or(Value::Null),
        );
        object.insert(
            "mode".to_string(),
            document_object
                .get("mode")
                .cloned()
                .unwrap_or_else(|| Value::String(keys::WORKLOAD_MODE_PIPELINE.to_string())),
        );
        object.insert(
            "reason".to_string(),
            document_object
                .get("reason")
                .cloned()
                .unwrap_or(Value::Null),
        );
        object.insert(
            "workflow".to_string(),
            document_object
                .get("workflow")
                .cloned()
                .unwrap_or(Value::Null),
        );
        object.insert("env".to_string(), env_value);
        object.insert("scrape".to_string(), scrape_value);
        workloads.insert(project, document);
    }
    Ok(workloads)
}

/// The hostname label pattern from the Python engine.
const HOSTNAME_LABEL_PATTERN: &str = r"^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$";
/// Traefik file names a route may not claim.
const RESERVED_TRAEFIK_FILE_NAMES: [&str; 2] = ["edge", "dashboard"];

/// Loads, validates and normalizes the optional `routes.yaml`.
fn parse_routes(
    config_directory: &Path,
    instance: &Value,
    hosts_by_id: &BTreeMap<String, Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<Option<Value>, ConfigError> {
    let path = config_directory.join(keys::ROUTES_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let instance_object = get_object(instance, "instance document")?;
    for required_field in [keys::ZONE_KEY, keys::OWNER_KEY] {
        if !instance_object.contains_key(required_field) {
            return Err(fail(format!(
                "{}: routes.yaml requires instance.yaml `{required_field}`",
                path.display()
            )));
        }
    }
    let document = load_checked_document(&path, keys::SCHEMA_ROUTES)?;
    let document_object = get_object(&document, "routes document")?;
    let zone = get_string_field(instance_object, keys::ZONE_KEY, "instance document")?;
    let portal_host = format!("login.{zone}");
    let reserved_labels: HashSet<String> =
        get_optional_array_field(document_object, "reserved_hostnames")
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
    let portal = document_object
        .get("portal")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let hostname_pattern = regex::Regex::new(HOSTNAME_LABEL_PATTERN).expect("hostname pattern");
    let mut routes: Vec<Value> = Vec::new();
    let mut seen_hostnames: HashSet<String> = HashSet::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut seen_compose_services: HashSet<(String, String)> = HashSet::new();
    let mut management_routes = 0;
    for (index, raw) in get_array_field(document_object, keys::ROUTES_KEY, "routes document")?
        .iter()
        .enumerate()
    {
        let prefix = format!("{}: $.routes[{index}]", path.display());
        let raw_object = get_object(raw, &prefix)?.clone();
        let hostname = get_string_field(&raw_object, "hostname", &prefix)?;
        let (label, suffix) = hostname.split_once('.').unwrap_or((hostname.as_str(), ""));
        if !hostname.contains('.') || suffix != zone || !hostname_pattern.is_match(label) {
            return Err(fail(format!(
                "{prefix}.hostname: route `{hostname}`: hostname must be \
                 one label under zone `{zone}`"
            )));
        }
        if hostname == portal_host {
            return Err(fail(format!(
                "{prefix}.hostname: route hostname `{hostname}` is reserved"
            )));
        }
        if reserved_labels.contains(label) {
            return Err(fail(format!(
                "{prefix}.hostname: route hostname `{hostname}` is reserved \
                 by reserved_hostnames"
            )));
        }
        require_unique(
            &mut seen_hostnames,
            &hostname,
            &format!("{prefix}.hostname"),
            "route hostname",
        )?;
        let name = get_optional_string_field(&raw_object, "name");
        if let Some(route_name) = &name {
            require_unique(
                &mut seen_names,
                route_name,
                &format!("{prefix}.name"),
                "route name",
            )?;
        }
        let via = get_string_field(&raw_object, "via", &prefix)?;
        let access = get_string_field(&raw_object, "access", &prefix)?;
        let bypass_paths: Vec<Value> =
            get_optional_array_field(&raw_object, "mfa_bypass_paths").to_vec();
        if access == keys::ACCESS_BROWSER_MFA && !portal {
            return Err(fail(format!(
                "{prefix}.access: route `{hostname}` browser-mfa \
                 requires the login portal"
            )));
        }
        if via == keys::VIA_TRAEFIK_MANAGEMENT {
            management_routes += 1;
            if management_routes > 1 {
                return Err(fail(format!(
                    "{prefix}.via: only one `traefik_management` route is allowed"
                )));
            }
            if access != keys::ACCESS_BROWSER_MFA {
                return Err(fail(format!(
                    "{prefix}.access: route `{hostname}` via \
                     traefik_management must use browser-mfa"
                )));
            }
            if !bypass_paths.is_empty() {
                return Err(fail(format!(
                    "{prefix}.mfa_bypass_paths: route `{hostname}` via \
                     traefik_management forbids mfa_bypass_paths"
                )));
            }
        }
        let allow_groups: Vec<Value> =
            get_optional_array_field(&raw_object, "allow_groups").to_vec();
        if !allow_groups.is_empty() && access != keys::ACCESS_BROWSER_MFA {
            return Err(fail(format!(
                "{prefix}.allow_groups: route `{hostname}` allow_groups \
                 requires access browser-mfa"
            )));
        }
        if !allow_groups.is_empty() && via == keys::VIA_TRAEFIK_MANAGEMENT {
            return Err(fail(format!(
                "{prefix}.allow_groups: route `{hostname}` via \
                 traefik_management forbids allow_groups"
            )));
        }
        let mut target_value = Value::Null;
        if let Some(target_raw) = raw_object.get("target").filter(|value| !value.is_null()) {
            let target_object = get_object(target_raw, &prefix)?;
            let target_host = get_string_field(target_object, "host", &prefix)?;
            let Some(target_host_value) = hosts_by_id.get(&target_host) else {
                return Err(fail(format!(
                    "{prefix}.target.host: route `{hostname}` target \
                     references unknown host `{target_host}`"
                )));
            };
            let target_addresses = target_host_value
                .get("addresses")
                .and_then(Value::as_object);
            if !target_addresses.is_some_and(|addresses| addresses.contains_key(keys::MESH_KEY)) {
                return Err(fail(format!(
                    "{prefix}.target.host: route `{hostname}`: target host \
                     `{target_host}` has no mesh address"
                )));
            }
            let target_path = target_object.get("path").cloned().unwrap_or(Value::Null);
            if via == keys::VIA_TRAEFIK
                && !target_path.is_null()
                && target_path.as_str() != Some("/")
            {
                return Err(fail(format!(
                    "{prefix}.target.path: route `{hostname}` Traefik target \
                     must be an HTTP(S) origin without a path"
                )));
            }
            let mut target = Map::new();
            target.insert("host".to_string(), Value::String(target_host));
            target.insert(
                "port".to_string(),
                get_field(target_object, "port", &prefix)?.clone(),
            );
            target.insert(
                "scheme".to_string(),
                target_object
                    .get("scheme")
                    .cloned()
                    .unwrap_or_else(|| Value::String(keys::DEFAULT_TARGET_SCHEME.to_string())),
            );
            target.insert("path".to_string(), target_path);
            target_value = Value::Object(target);
            if via == keys::VIA_TRAEFIK
                && name
                    .as_deref()
                    .is_some_and(|route_name| RESERVED_TRAEFIK_FILE_NAMES.contains(&route_name))
            {
                return Err(fail(format!(
                    "{prefix}.name: route `{hostname}` fixed Traefik file \
                     name `{}` is reserved",
                    name.as_deref().unwrap_or_default()
                )));
            }
        }
        let mut compose_value = Value::Null;
        if let Some(compose_raw) = raw_object.get("compose").filter(|value| !value.is_null()) {
            let compose_object = get_object(compose_raw, &prefix)?;
            let project = get_string_field(compose_object, "project", &prefix)?;
            let Some(workload) = workloads.get(&project) else {
                return Err(fail(format!(
                    "{prefix}.compose.project: route `{hostname}` compose \
                     references unknown workload `{project}`"
                )));
            };
            let workload_host_id = workload
                .get("host")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let workload_host = hosts_by_id
                .get(&workload_host_id)
                .expect("workload host validated during workload load");
            let host_addresses = workload_host.get("addresses").and_then(Value::as_object);
            if !host_addresses.is_some_and(|addresses| addresses.contains_key(keys::MESH_KEY)) {
                return Err(fail(format!(
                    "{prefix}.compose.project: route `{hostname}`: target \
                     host `{workload_host_id}` has no mesh address"
                )));
            }
            let service = get_string_field(compose_object, "service", &prefix)?;
            if !seen_compose_services.insert((project.clone(), service.clone())) {
                return Err(fail(format!(
                    "{prefix}.compose.service: duplicate compose service \
                     `{project}/{service}`"
                )));
            }
            compose_value = Value::Object(compose_object.clone());
        }
        let mut workload_value = Value::Null;
        if let Some(workload_raw) = raw_object.get("workload").filter(|value| !value.is_null()) {
            let workload_object = get_object(workload_raw, &prefix)?;
            if !compose_value.is_null() || target_value.is_null() {
                return Err(fail(format!(
                    "{prefix}.workload: route `{hostname}` workload requires \
                     a fixed target and no compose block"
                )));
            }
            let workload_project = get_string_field(workload_object, "project", &prefix)?;
            if !workloads.contains_key(&workload_project) {
                return Err(fail(format!(
                    "{prefix}.workload.project: route `{hostname}` workload \
                     references unknown workload `{workload_project}`"
                )));
            }
            workload_value = Value::Object(workload_object.clone());
        }
        let probe_module = get_optional_string_field(&raw_object, "probe_module");
        if probe_module.as_deref() == Some(keys::MODULE_TCP_CONNECT) {
            return Err(fail(format!(
                "{prefix}.probe_module: route `{hostname}` probe module \
                 must be an HTTP module"
            )));
        }
        let mut route = raw_object;
        route.insert(
            "name".to_string(),
            name.map(Value::String).unwrap_or(Value::Null),
        );
        route.insert("compose".to_string(), compose_value);
        route.insert("target".to_string(), target_value);
        route.insert(
            "probe_service".to_string(),
            route.get("probe_service").cloned().unwrap_or(Value::Null),
        );
        route.insert(
            "native_reason".to_string(),
            route.get("native_reason").cloned().unwrap_or(Value::Null),
        );
        route.insert("mfa_bypass_paths".to_string(), Value::Array(bypass_paths));
        route.insert("allow_groups".to_string(), Value::Array(allow_groups));
        route.insert(
            "probe_path".to_string(),
            route
                .get("probe_path")
                .cloned()
                .unwrap_or_else(|| Value::String(keys::DEFAULT_PROBE_PATH.to_string())),
        );
        route.insert(
            "probe_module".to_string(),
            probe_module.map(Value::String).unwrap_or(Value::Null),
        );
        route.insert("workload".to_string(), workload_value);
        route.insert(
            "label".to_string(),
            route.get("label").cloned().unwrap_or(Value::Null),
        );
        route.insert(
            "note".to_string(),
            route.get("note").cloned().unwrap_or(Value::Null),
        );
        routes.push(Value::Object(route));
    }
    let mut protected_routes: Vec<Value> = Vec::new();
    for (index, raw) in get_optional_array_field(document_object, "protected_routes")
        .iter()
        .enumerate()
    {
        let prefix = format!("{}: $.protected_routes[{index}]", path.display());
        let raw_object = get_object(raw, &prefix)?;
        let target = raw_object
            .get("target")
            .filter(|value| !value.is_null())
            .cloned();
        if let Some(target_value) = &target {
            let target_host = target_value
                .get("host")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !hosts_by_id.contains_key(target_host) {
                return Err(fail(format!(
                    "{prefix}.target.host: protected route `{}` target \
                     references unknown host `{target_host}`",
                    raw_object
                        .get("route")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                )));
            }
        }
        let entry_route = get_string_field(raw_object, "route", &prefix)?;
        let entry_hostname = get_optional_string_field(raw_object, "hostname");
        let entry_via = get_optional_string_field(raw_object, "via");
        let entry_access = get_optional_string_field(raw_object, "access");
        let entry_allow_bypass = raw_object
            .get("allow_mfa_bypass")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let references: Vec<&Value> = routes
            .iter()
            .filter(|route| {
                route.get("name").and_then(Value::as_str) == Some(entry_route.as_str())
                    || route
                        .get("compose")
                        .and_then(|compose| compose.get("project"))
                        .and_then(Value::as_str)
                        == Some(entry_route.as_str())
            })
            .collect();
        if references.is_empty() {
            return Err(fail(format!(
                "{prefix}.route: protected route `{entry_route}` \
                 references unknown route"
            )));
        }
        let matches: Vec<&Value> = references
            .iter()
            .copied()
            .filter(|route| {
                entry_hostname.is_none()
                    || route
                        .get("hostname")
                        .and_then(Value::as_str)
                        .map(|hostname| hostname.split('.').next().unwrap_or_default())
                        == entry_hostname.as_deref()
            })
            .collect();
        if matches.is_empty() {
            let hostname = references[0]
                .get("hostname")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            return Err(fail(format!(
                "{prefix}.hostname: protected route `{hostname}` \
                 requires hostname label `{}`",
                entry_hostname.as_deref().unwrap_or_default()
            )));
        }
        for route in &matches {
            let hostname = route
                .get("hostname")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if let Some(required_via) = &entry_via
                && route.get("via").and_then(Value::as_str) != Some(required_via.as_str())
            {
                return Err(fail(format!(
                    "{prefix}.via: protected route `{hostname}` \
                         requires via `{required_via}`"
                )));
            }
            if let Some(required_access) = &entry_access
                && route.get("access").and_then(Value::as_str) != Some(required_access.as_str())
            {
                return Err(fail(format!(
                    "{prefix}.access: protected route `{hostname}` \
                         requires access `{required_access}`"
                )));
            }
            let route_bypass = route
                .get("mfa_bypass_paths")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty());
            if !entry_allow_bypass && route_bypass {
                return Err(fail(format!(
                    "{prefix}.allow_mfa_bypass: protected route `{hostname}` \
                     forbids mfa_bypass_paths"
                )));
            }
            if let Some(required_target) = &target {
                let required_host = required_target
                    .get("host")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let required_port = required_target.get("port").cloned().unwrap_or(Value::Null);
                let route_target = route.get("target").filter(|value| !value.is_null());
                let matches_target = route_target.is_some_and(|actual| {
                    actual.get("host").and_then(Value::as_str) == Some(required_host)
                        && actual.get("port") == Some(&required_port)
                });
                if !matches_target {
                    return Err(fail(format!(
                        "{prefix}.target: protected route `{hostname}` \
                         requires target `{required_host}:{required_port}`"
                    )));
                }
            }
        }
        let mut entry = Map::new();
        entry.insert("route".to_string(), Value::String(entry_route));
        entry.insert(
            "hostname".to_string(),
            entry_hostname.map(Value::String).unwrap_or(Value::Null),
        );
        entry.insert(
            "via".to_string(),
            entry_via.map(Value::String).unwrap_or(Value::Null),
        );
        entry.insert(
            "access".to_string(),
            entry_access.map(Value::String).unwrap_or(Value::Null),
        );
        entry.insert(
            "allow_mfa_bypass".to_string(),
            Value::Bool(entry_allow_bypass),
        );
        entry.insert("target".to_string(), target.unwrap_or(Value::Null));
        protected_routes.push(Value::Object(entry));
    }
    let route_by_name: BTreeMap<String, Value> = routes
        .iter()
        .filter_map(|route| {
            route
                .get("name")
                .and_then(Value::as_str)
                .map(|name| (name.to_string(), route.clone()))
        })
        .collect();
    let mut oidc_clients: Vec<Value> = Vec::new();
    let mut seen_client_ids: HashSet<String> = HashSet::new();
    for (index, raw) in get_optional_array_field(document_object, "oidc_clients")
        .iter()
        .enumerate()
    {
        let prefix = format!("{}: $.oidc_clients[{index}]", path.display());
        let mut client = get_object(raw, &prefix)?.clone();
        let client_id = get_string_field(&client, "id", &prefix)?;
        require_unique(
            &mut seen_client_ids,
            &client_id,
            &format!("{prefix}.id"),
            "OIDC client id",
        )?;
        let route_name = get_string_field(&client, "route", &prefix)?;
        if !route_by_name.contains_key(&route_name) {
            return Err(fail(format!(
                "{prefix}.route: OIDC client `{client_id}` references \
                 unknown route `{route_name}`"
            )));
        }
        client.insert(
            "allow_groups".to_string(),
            Value::Array(get_optional_array_field(&client.clone(), "allow_groups").to_vec()),
        );
        oidc_clients.push(Value::Object(client));
    }
    let mut normalized = Map::new();
    normalized.insert("portal".to_string(), Value::Bool(portal));
    normalized.insert(
        "metrics".to_string(),
        document_object
            .get("metrics")
            .cloned()
            .unwrap_or(Value::Bool(false)),
    );
    normalized.insert(
        "session_cookie".to_string(),
        get_field(document_object, "session_cookie", "routes document")?.clone(),
    );
    normalized.insert(
        "traefik_label".to_string(),
        get_field(document_object, "traefik_label", "routes document")?.clone(),
    );
    normalized.insert(
        "wildcard_cert".to_string(),
        document_object
            .get("wildcard_cert")
            .cloned()
            .unwrap_or(Value::Bool(false)),
    );
    let mut reserved: Vec<String> = reserved_labels.into_iter().collect();
    reserved.sort();
    normalized.insert(
        "reserved_hostnames".to_string(),
        Value::Array(reserved.into_iter().map(Value::String).collect()),
    );
    normalized.insert("oidc_clients".to_string(), Value::Array(oidc_clients));
    normalized.insert(
        "protected_routes".to_string(),
        Value::Array(protected_routes),
    );
    normalized.insert(keys::ROUTES_KEY.to_string(), Value::Array(routes));
    Ok(Some(Value::Object(normalized)))
}

/// Selects the IP for a local probe from a host.
fn resolve_probe_address(
    host: &Value,
    explicit_address: Option<&str>,
    context: &str,
) -> Result<String, ConfigError> {
    let addresses = host
        .get("addresses")
        .and_then(Value::as_object)
        .ok_or_else(|| fail(format!("{context}: host has no addresses")))?;
    let selected = match explicit_address {
        Some(key) => addresses.get(key),
        None => addresses
            .get(keys::LAN_KEY)
            .or_else(|| addresses.get(keys::MESH_KEY)),
    };
    selected
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| fail(format!("{context}: host has no probe address")))
}

/// Builds one local probe's target string from its host and definition.
fn local_probe_target(host: Option<&Value>, probe: &Value) -> Result<String, ConfigError> {
    if let Some(internal) = probe
        .get("internal_target")
        .filter(|value| !value.is_null())
    {
        return Ok(internal.as_str().unwrap_or_default().to_string());
    }
    let host = host.ok_or_else(|| fail("local probe has no host"))?;
    let explicit = probe.get("address").and_then(Value::as_str);
    let ip = resolve_probe_address(host, explicit, "probe")?;
    let module = probe
        .get("module")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if module == keys::MODULE_TCP_CONNECT {
        let port = probe.get("port").cloned().unwrap_or(Value::Null);
        return Ok(format!("{ip}:{port}"));
    }
    let port_suffix = match probe.get("port") {
        Some(port) if !port.is_null() => format!(":{port}"),
        _ => String::new(),
    };
    let scheme = probe
        .get("scheme")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let path_value = probe
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(format!("{scheme}://{ip}{port_suffix}{path_value}"))
}

/// Maps route names and compose projects to their route definitions.
fn build_route_probe_lookup(routes: Option<&Value>) -> BTreeMap<String, Value> {
    let mut lookup = BTreeMap::new();
    let Some(routes) = routes else {
        return lookup;
    };
    for route in routes
        .get(keys::ROUTES_KEY)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        if let Some(name) = route.get("name").and_then(Value::as_str) {
            lookup.insert(name.to_string(), route.clone());
        }
        if let Some(project) = route
            .get("compose")
            .and_then(|compose| compose.get("project"))
            .and_then(Value::as_str)
        {
            lookup
                .entry(project.to_string())
                .or_insert_with(|| route.clone());
        }
    }
    lookup
}

/// Returns the workload host id and TCP port a route targets.
fn route_probe_host_port(
    route: &Value,
    workloads: &BTreeMap<String, Value>,
) -> Result<(String, Value), ConfigError> {
    if let Some(compose) = route.get("compose").filter(|value| !value.is_null()) {
        let project = compose
            .get("project")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let host = workloads
            .get(&project)
            .and_then(|workload| workload.get("host"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return Ok((host, compose.get("port").cloned().unwrap_or(Value::Null)));
    }
    let Some(target) = route.get("target").filter(|value| !value.is_null()) else {
        let name = route
            .get("name")
            .map(|value| match value.as_str() {
                Some(text) => text.to_string(),
                None => "None".to_string(),
            })
            .unwrap_or_else(|| "None".to_string());
        return Err(fail(format!(
            "route `{name}` has no host or port for a probe"
        )));
    };
    Ok((
        target
            .get("host")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        target.get("port").cloned().unwrap_or(Value::Null),
    ))
}

/// Loads, validates and normalizes the optional `probes.yaml`.
fn parse_probes(
    config_directory: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: Option<&Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<Vec<Value>, ConfigError> {
    let path = config_directory.join(keys::PROBES_FILE);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let document = load_checked_document(&path, keys::SCHEMA_PROBES)?;
    let document_object = get_object(&document, "probes document")?;
    let lookup = build_route_probe_lookup(routes);
    let mut probes: Vec<Value> = Vec::new();
    for (index, raw) in get_array_field(document_object, keys::PROBES_KEY, "probes document")?
        .iter()
        .enumerate()
    {
        let prefix = format!("{}: $.probes[{index}]", path.display());
        let mut probe = get_object(raw, &prefix)?.clone();
        let service = get_string_field(&probe, "service", &prefix)?;
        if let Some(internal_target) = probe
            .get("internal_target")
            .filter(|value| !value.is_null())
            .cloned()
        {
            let module = probe
                .get("module")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| keys::MODULE_HTTP_2XX.to_string());
            probe.insert("host".to_string(), Value::Null);
            probe.insert("port".to_string(), Value::Null);
            probe.insert("scheme".to_string(), Value::Null);
            probe.insert("path".to_string(), Value::Null);
            probe.insert("address".to_string(), Value::Null);
            probe.insert("module".to_string(), Value::String(module));
            probe.insert("internal_target".to_string(), internal_target);
            probe.insert("route".to_string(), Value::Null);
            probes.push(Value::Object(probe));
            continue;
        }
        let route_key = get_optional_string_field(&probe, "route");
        let (host_id, port, module) = if let Some(route_key_text) = &route_key {
            let route = lookup.get(route_key_text).ok_or_else(|| {
                fail(format!(
                    "{prefix}.route: probe `{service}` references \
                     unknown route `{route_key_text}`"
                ))
            })?;
            let (route_host, route_port) = route_probe_host_port(route, workloads)?;
            let port = probe
                .get("port")
                .filter(|value| !value.is_null())
                .cloned()
                .unwrap_or(route_port);
            let module = get_optional_string_field(&probe, "module").unwrap_or_else(|| {
                route
                    .get("probe_module")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| keys::MODULE_HTTP_2XX.to_string())
            });
            (route_host, port, module)
        } else {
            let host_id = get_string_field(&probe, "host", &prefix)?;
            let port = probe.get("port").cloned().unwrap_or(Value::Null);
            let module = get_string_field(&probe, "module", &prefix)?;
            (host_id, port, module)
        };
        let Some(host) = hosts_by_id.get(&host_id) else {
            return Err(fail(format!(
                "{prefix}.host: probe `{service}` references unknown host `{host_id}`"
            )));
        };
        let explicit_address = get_optional_string_field(&probe, "address");
        let host_addresses = host.get("addresses").and_then(Value::as_object);
        if let Some(explicit) = &explicit_address {
            if !host_addresses.is_some_and(|addresses| addresses.contains_key(explicit.as_str())) {
                return Err(fail(format!(
                    "{prefix}.address: probe `{service}`: host `{host_id}` \
                     has no {explicit} address"
                )));
            }
        } else if !host_addresses.is_some_and(|addresses| {
            addresses.contains_key(keys::LAN_KEY) || addresses.contains_key(keys::MESH_KEY)
        }) {
            return Err(fail(format!(
                "{prefix}.host: probe `{service}`: host `{host_id}` has no \
                 lan or mesh address"
            )));
        }
        let (scheme_value, path_value) = if module == keys::MODULE_TCP_CONNECT {
            if port.is_null() {
                return Err(fail(format!(
                    "{prefix}.port: probe `{service}` tcp_connect requires a port"
                )));
            }
            (Value::Null, Value::Null)
        } else {
            (
                probe
                    .get("scheme")
                    .cloned()
                    .unwrap_or_else(|| Value::String(keys::DEFAULT_TARGET_SCHEME.to_string())),
                probe
                    .get("path")
                    .cloned()
                    .unwrap_or_else(|| Value::String(keys::DEFAULT_PROBE_PATH.to_string())),
            )
        };
        probe.insert("host".to_string(), Value::String(host_id));
        probe.insert("port".to_string(), port);
        probe.insert("scheme".to_string(), scheme_value);
        probe.insert("path".to_string(), path_value);
        probe.insert(
            "address".to_string(),
            explicit_address.map(Value::String).unwrap_or(Value::Null),
        );
        probe.insert("module".to_string(), Value::String(module));
        probe.insert("internal_target".to_string(), Value::Null);
        probe.insert(
            "route".to_string(),
            route_key.map(Value::String).unwrap_or(Value::Null),
        );
        probes.push(Value::Object(probe));
    }
    let mut seen_probes: HashSet<(String, String, String)> = HashSet::new();
    for probe in &probes {
        let host = probe
            .get("host")
            .and_then(Value::as_str)
            .and_then(|host_id| hosts_by_id.get(host_id));
        let target = local_probe_target(host, probe)?;
        let key = (
            target.clone(),
            probe
                .get("module")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            probe
                .get("service")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        );
        if !seen_probes.insert(key) {
            return Err(fail(format!(
                "{}: duplicate probe `{}` for `{target}`",
                path.display(),
                probe
                    .get("service")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            )));
        }
    }
    Ok(probes)
}

/// Validates `svc:<host>/...` references in one label mapping.
fn validate_label_service_references(
    labels: &Map<String, Value>,
    owner: &str,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    for (label_key, label_value) in labels {
        let Some(text) = label_value.as_str() else {
            continue;
        };
        for segment in text.split(',') {
            let segment = segment.trim();
            let Some(target) = segment.strip_prefix("svc:") else {
                continue;
            };
            let referenced_host = target.split('/').next().unwrap_or_default();
            if !target.contains('/') || referenced_host.is_empty() {
                return Err(fail(format!(
                    "{owner} label `{label_key}` has malformed service \
                     target `{segment}`"
                )));
            }
            if !hosts_by_id.contains_key(referenced_host) {
                return Err(fail(format!(
                    "{owner} label `{label_key}` references unknown host \
                     `{referenced_host}`"
                )));
            }
        }
    }
    Ok(())
}

/// Validates role, parent and otti server references across hosts.
fn validate_host_references(
    instance: &Value,
    hosts: &[Value],
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    let instance_object = get_object(instance, "instance document")?;
    let roles = get_object_field(instance_object, keys::ROLES_KEY, "instance document")?;
    for (role, host_id) in roles {
        let host_text = host_id.as_str().unwrap_or_default();
        if !hosts_by_id.contains_key(host_text) {
            return Err(fail(format!(
                "instance.roles.{role} references unknown host `{host_text}`"
            )));
        }
    }
    for host in hosts {
        let host_id = host
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let parent = host
            .get("parent")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(parent_id) = &parent {
            if !hosts_by_id.contains_key(parent_id) {
                return Err(fail(format!(
                    "host `{host_id}` parent references unknown host `{parent_id}`"
                )));
            }
            let mut seen: HashSet<String> = HashSet::from([host_id.clone()]);
            let mut current = Some(parent_id.clone());
            while let Some(current_id) = current {
                if !seen.insert(current_id.clone()) {
                    return Err(fail(format!("host `{host_id}` parent cycle")));
                }
                current = hosts_by_id
                    .get(&current_id)
                    .and_then(|value| value.get("parent"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
        }
        let Some(otti) = host.get("otti").filter(|value| !value.is_null()) else {
            continue;
        };
        if otti.get("kind").and_then(Value::as_str) != Some("agent") {
            continue;
        }
        let server_host_id = roles
            .get(keys::ROLE_OTTI_SERVER)
            .and_then(Value::as_str)
            .unwrap_or_default();
        let server_host = &hosts_by_id[server_host_id];
        let server_key = otti
            .get("server")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let server_addresses = server_host.get("addresses").and_then(Value::as_object);
        if !server_addresses.is_some_and(|addresses| addresses.contains_key(&server_key)) {
            return Err(fail(format!(
                "role `otti_server` host `{server_host_id}` has no {server_key} address"
            )));
        }
    }
    for host in hosts {
        let Some(otti) = host.get("otti").filter(|value| !value.is_null()) else {
            continue;
        };
        if otti.get("kind").and_then(Value::as_str) != Some("agent") {
            continue;
        }
        let host_id = host.get("id").and_then(Value::as_str).unwrap_or_default();
        if let Some(labels) = otti.get("labels").and_then(Value::as_object) {
            validate_label_service_references(labels, &format!("host `{host_id}`"), hosts_by_id)?;
        }
        for service in otti
            .get("native_services")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if let Some(labels) = service.get("labels").and_then(Value::as_object) {
                let service_name = service
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                validate_label_service_references(
                    labels,
                    &format!("host `{host_id}` native service `{service_name}`"),
                    hosts_by_id,
                )?;
            }
        }
    }
    Ok(())
}

/// Validates role-based listener addresses and native route labels.
fn validate_route_references(
    instance: &Value,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: Option<&Value>,
) -> Result<(), ConfigError> {
    let instance_object = get_object(instance, "instance document")?;
    let mut route_by_name: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(routes_value) = routes {
        let roles = get_object_field(instance_object, keys::ROLES_KEY, "instance document")?;
        for role_key in [keys::ROLE_INGRESS_ROUTING, keys::ROLE_INGRESS_EDGE] {
            if !roles.contains_key(role_key) {
                return Err(fail(format!(
                    "routes.yaml requires instance.roles.{role_key}"
                )));
            }
        }
        let routing_id = roles
            .get(keys::ROLE_INGRESS_ROUTING)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let edge_id = roles
            .get(keys::ROLE_INGRESS_EDGE)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        for route in routes_value
            .get(keys::ROUTES_KEY)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if let Some(name) = route.get("name").and_then(Value::as_str) {
                route_by_name.insert(name.to_string(), route.clone());
            }
        }
        let routing_host = &hosts_by_id[routing_id.as_str()];
        let edge_host = &hosts_by_id[edge_id.as_str()];
        let routing_addresses = routing_host.get("addresses").and_then(Value::as_object);
        if !routing_addresses.is_some_and(|addresses| addresses.contains_key(keys::MESH_KEY)) {
            return Err(fail(format!(
                "role `ingress_routing` host `{routing_id}` has no mesh address"
            )));
        }
        let edge_addresses = edge_host.get("addresses").and_then(Value::as_object);
        if !edge_addresses.is_some_and(|addresses| addresses.contains_key(keys::MESH_KEY)) {
            return Err(fail(format!(
                "role `ingress_edge` host `{edge_id}` has no mesh address"
            )));
        }
    }
    for host in hosts_by_id.values() {
        let Some(otti) = host.get("otti").filter(|value| !value.is_null()) else {
            continue;
        };
        if otti.get("kind").and_then(Value::as_str) != Some("agent") {
            continue;
        }
        let host_id = host.get("id").and_then(Value::as_str).unwrap_or_default();
        for service in otti
            .get("native_services")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            let Some(route_name) = service.get("route").and_then(Value::as_str) else {
                continue;
            };
            let service_name = service
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let Some(route) = route_by_name.get(route_name) else {
                return Err(fail(format!(
                    "host `{host_id}` native service `{service_name}` \
                     route references unknown route `{route_name}`"
                )));
            };
            if route.get("access").and_then(Value::as_str) != Some(keys::ACCESS_NATIVE) {
                return Err(fail(format!(
                    "host `{host_id}` native service `{service_name}` \
                     route `{route_name}` must have native access"
                )));
            }
        }
    }
    Ok(())
}

/// Resolves configured blueprint overlay directories relative to the config.
fn resolve_blueprint_directories(
    config_directory: &Path,
    instance: &Value,
) -> Result<Vec<PathBuf>, ConfigError> {
    let mut directories = Vec::new();
    let entries = instance
        .as_object()
        .map(|object| get_optional_array_field(object, keys::BLUEPRINT_DIRECTORIES_KEY).to_vec())
        .unwrap_or_default();
    for entry in entries {
        let entry_text = entry.as_str().unwrap_or_default().to_string();
        let directory = config_directory.join(&entry_text);
        let canonical = directory.canonicalize().map_err(|_| {
            fail(format!(
                "{}: $.blueprint_directories: `{entry_text}` is not a directory",
                config_directory.join(keys::INSTANCE_FILE).display()
            ))
        })?;
        if !canonical.is_dir() {
            return Err(fail(format!(
                "{}: $.blueprint_directories: `{entry_text}` is not a directory",
                config_directory.join(keys::INSTANCE_FILE).display()
            )));
        }
        directories.push(canonical);
    }
    Ok(directories)
}

/// Loads and fully validates one config directory.
pub fn load_config(config_directory: &Path) -> Result<Config, ConfigError> {
    if !config_directory.is_dir() {
        return Err(fail(format!(
            "{}: config directory not found",
            config_directory.display()
        )));
    }
    let instance = parse_instance(config_directory)?;
    let blueprint_directories = resolve_blueprint_directories(config_directory, &instance)?;
    let networks = get_instance_networks(&instance);
    let (hosts, hosts_by_id) = parse_hosts(config_directory, &networks)?;
    let workloads = load_workloads(config_directory, &hosts_by_id, &instance)?;
    let routes = parse_routes(config_directory, &instance, &hosts_by_id, &workloads)?;
    let probes = parse_probes(config_directory, &hosts_by_id, routes.as_ref(), &workloads)?;
    validate_host_references(&instance, &hosts, &hosts_by_id)?;
    validate_route_references(&instance, &hosts_by_id, routes.as_ref())?;
    Ok(Config {
        instance,
        hosts,
        hosts_by_id,
        routes,
        probes,
        workloads,
        blueprint_directories,
    })
}
