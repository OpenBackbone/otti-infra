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
use std::sync::Mutex;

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
    fn get_duplicate_key_text(&self) -> String {
        match self {
            YamlValue::Str(value) => format!("str:{value}"),
            other => format!("json:{}", other.convert_to_json().unwrap_or(Value::Null)),
        }
    }
}

/// Visitor that builds a `YamlValue`, rejecting duplicate mapping keys.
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
            let duplicate_key = key.get_duplicate_key_text();
            if !seen.insert(duplicate_key) {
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

impl<'de> Deserialize<'de> for YamlValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(YamlVisitor)
    }
}

/// Builds the compiled JSON Schema validator for one schema name.
fn build_validator(schema_name: &str) -> Result<jsonschema::Validator, ConfigError> {
    let text = match schema_name {
        keys::SCHEMA_INSTANCE => keys::SCHEMA_INSTANCE_JSON,
        keys::SCHEMA_HOSTS => keys::SCHEMA_HOSTS_JSON,
        keys::SCHEMA_ROUTES => keys::SCHEMA_ROUTES_JSON,
        keys::SCHEMA_PROBES => keys::SCHEMA_PROBES_JSON,
        keys::SCHEMA_WORKLOAD => keys::SCHEMA_WORKLOAD_JSON,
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
    let cache = keys::SCHEMA_VALIDATORS.get_or_init(|| Mutex::new(BTreeMap::new()));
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
        let quote = match (content.contains('\''), content.contains('"')) {
            (true, false) => '"',
            _ => '\'',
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
        match segment.parse::<usize>() {
            Ok(_) => rendered.push_str(&format!("[{segment}]")),
            Err(_) => {
                rendered.push('.');
                rendered.push_str(&segment);
            }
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
    if prefix > keys::IPV4_BITS {
        return None;
    }
    let mask = match prefix {
        0 => 0,
        _ => u32::MAX << (keys::IPV4_BITS - prefix),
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
    let mut transport = get_object_field(raw_object, keys::TRANSPORT_KEY, context)?.clone();
    if let Some(address) = transport.get(keys::ADDRESS_KEY).and_then(Value::as_str) {
        let canonical = IpAddr::from_str(address)
            .map(|parsed| parsed.to_string())
            .unwrap_or_else(|_| address.to_string());
        transport.insert(keys::ADDRESS_KEY.to_string(), Value::String(canonical));
    }
    let mut normalized = Map::new();
    normalized.insert(
        keys::METADATA_KEY.to_string(),
        get_object_field(raw_object, keys::METADATA_KEY, context)?
            .clone()
            .into(),
    );
    normalized.insert(
        keys::TTL_SECONDS_KEY.to_string(),
        raw_object
            .get(keys::TTL_SECONDS_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    normalized.insert(
        keys::MAC_ADDRESS_KEY.to_string(),
        raw_object
            .get(keys::MAC_ADDRESS_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    normalized.insert(keys::TRANSPORT_KEY.to_string(), Value::Object(transport));
    Ok(Value::Object(normalized))
}

/// Normalizes one `inventory` otti document, tagging it with its kind.
fn parse_inventory_otti(
    raw_object: &Map<String, Value>,
    context: &str,
) -> Result<Value, ConfigError> {
    let inventory_value = get_field(raw_object, keys::INVENTORY_KEY, context)?;
    let normalized = parse_inventory(inventory_value, context)?
        .as_object()
        .expect("inventory object")
        .clone();
    let mut with_kind = Map::new();
    with_kind.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::OTTI_INVENTORY_KIND.to_string()),
    );
    with_kind.extend(normalized);
    Ok(Value::Object(with_kind))
}

/// Returns a document's labels object, or an empty object when absent.
fn get_labels_object_value(object: &Map<String, Value>) -> Value {
    object
        .get(keys::LABELS_KEY)
        .and_then(Value::as_object)
        .cloned()
        .map(Value::Object)
        .unwrap_or_else(|| Value::Object(Map::new()))
}

/// Normalizes one native service document of an agent host.
fn parse_native_service(service: &Value, context: &str) -> Result<Value, ConfigError> {
    let mut service_object = get_object(service, context)?.clone();
    let route = service_object
        .get(keys::ROUTE_KEY)
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_string);
    service_object.insert(
        keys::LABELS_KEY.to_string(),
        get_labels_object_value(&service_object),
    );
    service_object.insert(
        keys::ROUTE_KEY.to_string(),
        route.map(Value::String).unwrap_or(Value::Null),
    );
    service_object.insert(
        keys::METADATA_KEY.to_string(),
        get_object_field(&service_object.clone(), keys::METADATA_KEY, context)
            .map(|metadata| Value::Object(metadata.clone()))
            .unwrap_or_else(|_| Value::Object(Map::new())),
    );
    Ok(Value::Object(service_object))
}

/// Normalizes one `agent` otti document around its normalized native services.
fn parse_agent_otti(raw_object: &Map<String, Value>, native_services: Vec<Value>) -> Value {
    let mut agent = raw_object.clone();
    agent.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::OTTI_AGENT_KIND.to_string()),
    );
    agent
        .entry(keys::DESIGNATION_KEY.to_string())
        .or_insert_with(|| Value::String(keys::DEFAULT_OTTI_DESIGNATION.to_string()));
    agent
        .entry(keys::ACCESS_SCOPE_KEY.to_string())
        .or_insert_with(|| Value::String(keys::DEFAULT_OTTI_ACCESS_SCOPE.to_string()));
    agent.insert(
        keys::LABELS_KEY.to_string(),
        get_labels_object_value(raw_object),
    );
    agent.insert(
        keys::GRAFANA_KEY.to_string(),
        raw_object
            .get(keys::GRAFANA_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    agent.insert(
        keys::COLLECTORS_KEY.to_string(),
        Value::Array(get_optional_array_field(raw_object, keys::COLLECTORS_KEY).to_vec()),
    );
    agent.insert(
        keys::NATIVE_SERVICES_KEY.to_string(),
        Value::Array(native_services),
    );
    Value::Object(agent)
}

/// Normalizes one validated host `otti` block.
fn parse_otti(raw: Option<&Value>, context: &str) -> Result<Option<Value>, ConfigError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let raw_object = get_object(raw, context)?;
    if raw_object.contains_key(keys::INVENTORY_KEY) {
        return parse_inventory_otti(raw_object, context).map(Some);
    }
    let mut native_services = Vec::new();
    for service in get_optional_array_field(raw_object, keys::NATIVE_SERVICES_KEY) {
        native_services.push(parse_native_service(service, context)?);
    }
    Ok(Some(parse_agent_otti(raw_object, native_services)))
}

/// Builds one endpoint URL from its scheme, address, port and path.
fn build_native_endpoint_url(endpoint_object: &Map<String, Value>, address: &str) -> String {
    let scheme = endpoint_object
        .get(keys::SCHEME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut url = format!("{scheme}://{address}");
    if let Some(port) = endpoint_object.get(keys::PORT_KEY)
        && !port.is_null()
    {
        url.push_str(&format!(":{port}"));
    }
    if let Some(path_value) = endpoint_object.get(keys::PATH_KEY).and_then(Value::as_str) {
        url.push_str(path_value);
    }
    url
}

/// Derives lan and mesh URLs for one native service from its raw endpoints.
fn derive_native_service_endpoint_urls(
    host_id: &str,
    addresses: &Map<String, Value>,
    raw_service: &Value,
    service: &mut Value,
    index: usize,
    service_index: usize,
    path: &Path,
) -> Result<(), ConfigError> {
    let service_name = service
        .get(keys::NAME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    for (address_key, endpoint_key, url_key) in [
        (keys::LAN_KEY, keys::LAN_ENDPOINT_KEY, keys::LAN_URL_KEY),
        (keys::MESH_KEY, keys::MESH_ENDPOINT_KEY, keys::MESH_URL_KEY),
    ] {
        let Some(endpoint) = raw_service.get(endpoint_key) else {
            continue;
        };
        let endpoint_object = get_object(endpoint, "native service endpoint")?;
        let metadata = service
            .get_mut(keys::METADATA_KEY)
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
        let url = build_native_endpoint_url(endpoint_object, address);
        metadata.insert(url_key.to_string(), Value::String(url));
    }
    Ok(())
}

/// Applies endpoint URL derivation to every native service of one agent host.
fn derive_native_services_endpoints(
    host_id: &str,
    addresses: &Map<String, Value>,
    raw_services: &[Value],
    services: &mut [Value],
    index: usize,
    path: &Path,
) -> Result<(), ConfigError> {
    for (service_index, service) in services.iter_mut().enumerate() {
        let raw_service = &raw_services[service_index];
        derive_native_service_endpoint_urls(
            host_id,
            addresses,
            raw_service,
            service,
            index,
            service_index,
            path,
        )?;
    }
    Ok(())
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
    if otti.get(keys::KIND_KEY).and_then(Value::as_str) != Some(keys::OTTI_AGENT_KIND) {
        return Ok(());
    }
    let raw_services: Vec<Value> = raw_otti
        .and_then(Value::as_object)
        .map(|raw_object| get_optional_array_field(raw_object, keys::NATIVE_SERVICES_KEY).to_vec())
        .unwrap_or_default();
    let services = otti
        .get_mut(keys::NATIVE_SERVICES_KEY)
        .and_then(Value::as_array_mut)
        .ok_or_else(|| fail("otti native_services must be a list"))?;
    derive_native_services_endpoints(host_id, addresses, &raw_services, services, index, path)
}

/// Parses and validates the address fields of one host.
fn parse_host_addresses(
    raw_object: &Map<String, Value>,
    networks: &BTreeMap<String, (u32, u32)>,
    context: &str,
    host_id: &str,
) -> Result<Map<String, Value>, ConfigError> {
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
    Ok(addresses)
}

/// Normalizes the ssh block of one host, defaulting its alias to the host alias.
fn parse_host_ssh(
    raw_object: &Map<String, Value>,
    alias: &Option<String>,
    context: &str,
) -> Result<Value, ConfigError> {
    let mut ssh_value = Value::Null;
    if let Some(raw_ssh) = raw_object.get(keys::SSH_KEY)
        && !raw_ssh.is_null()
    {
        let mut ssh_object = get_object(raw_ssh, context)?.clone();
        let ssh_alias = ssh_object
            .get(keys::ALIAS_KEY)
            .cloned()
            .unwrap_or_else(|| match alias {
                Some(text) => Value::String(text.clone()),
                None => Value::Null,
            });
        ssh_object.insert(keys::ALIAS_KEY.to_string(), ssh_alias);
        ssh_object.insert(
            keys::IDENTITY_FILE_KEY.to_string(),
            ssh_object
                .get(keys::IDENTITY_FILE_KEY)
                .cloned()
                .unwrap_or(Value::Null),
        );
        ssh_value = Value::Object(ssh_object);
    }
    Ok(ssh_value)
}

/// Rejects duplicate native service names on one agent host.
fn validate_native_service_names(
    otti_value: &Option<Value>,
    context: &str,
    host_id: &str,
) -> Result<(), ConfigError> {
    let Some(otti) = otti_value else {
        return Ok(());
    };
    if otti.get(keys::KIND_KEY).and_then(Value::as_str) != Some(keys::OTTI_AGENT_KIND) {
        return Ok(());
    }
    let mut names: HashSet<String> = HashSet::new();
    for service in get_native_services(otti) {
        let name = service
            .get(keys::NAME_KEY)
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
    Ok(())
}

/// Rejects a node exporter job host on a host without a lan address.
fn validate_host_monitoring(
    monitoring_value: &Value,
    addresses: &Map<String, Value>,
    context: &str,
    host_id: &str,
) -> Result<(), ConfigError> {
    if let Some(monitoring) = monitoring_value.as_object()
        && monitoring
            .get(keys::NODE_EXPORTER_JOB_HOST_KEY)
            .is_some_and(|value| !value.is_null())
        && !addresses.contains_key(keys::LAN_KEY)
    {
        return Err(fail(format!(
            "{context}.monitoring.node_exporter_job_host: \
             host `{host_id}` has no lan address"
        )));
    }
    Ok(())
}

/// The parsed parts of one host that its normalized document is built from.
struct HostValueParts {
    addresses: Map<String, Value>,
    ssh_value: Value,
    deploy_value: Value,
    otti_value: Option<Value>,
    monitoring_value: Value,
}

/// Builds the normalized document of one host from its parsed parts.
fn build_host_value(
    host_id: String,
    alias: Option<String>,
    raw_object: &Map<String, Value>,
    context: &str,
    parts: HostValueParts,
) -> Result<Value, ConfigError> {
    let HostValueParts {
        addresses,
        ssh_value,
        deploy_value,
        otti_value,
        monitoring_value,
    } = parts;
    let mut host = Map::new();
    host.insert(keys::ID_KEY.to_string(), Value::String(host_id));
    host.insert(
        keys::ALIAS_KEY.to_string(),
        alias.map(Value::String).unwrap_or(Value::Null),
    );
    host.insert(
        keys::KIND_KEY.to_string(),
        get_field(raw_object, keys::KIND_KEY, context)?.clone(),
    );
    host.insert(
        keys::PARENT_KEY.to_string(),
        raw_object
            .get(keys::PARENT_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    host.insert(keys::ADDRESSES_KEY.to_string(), Value::Object(addresses));
    host.insert(keys::SSH_KEY.to_string(), ssh_value);
    host.insert(keys::DEPLOY_KEY.to_string(), deploy_value);
    host.insert(
        keys::OTTI_KEY.to_string(),
        otti_value.unwrap_or(Value::Null),
    );
    host.insert(keys::MONITORING_KEY.to_string(), monitoring_value);
    Ok(Value::Object(host))
}

/// Returns the id and alias of one host, claiming both as seen.
fn get_host_identity(
    raw_object: &Map<String, Value>,
    context: &str,
    seen_ids: &mut HashSet<String>,
    seen_aliases: &mut HashSet<String>,
) -> Result<(String, Option<String>), ConfigError> {
    let host_id = get_string_field(raw_object, keys::ID_KEY, context)?;
    require_unique(seen_ids, &host_id, &format!("{context}.id"), "host id")?;
    let alias = get_optional_string_field(raw_object, keys::ALIAS_KEY);
    if let Some(alias_text) = &alias {
        require_unique(
            seen_aliases,
            alias_text,
            &format!("{context}.alias"),
            "host alias",
        )?;
    }
    Ok((host_id, alias))
}

/// Parses one `hosts.yaml` entry into its normalized document.
fn parse_host(
    raw: &Value,
    index: usize,
    path: &Path,
    networks: &BTreeMap<String, (u32, u32)>,
    seen_ids: &mut HashSet<String>,
    seen_aliases: &mut HashSet<String>,
) -> Result<Value, ConfigError> {
    let context = format!("{}: $.hosts[{index}]", path.display());
    let raw_object = get_object(raw, &context)?;
    let (host_id, alias) = get_host_identity(raw_object, &context, seen_ids, seen_aliases)?;
    let addresses = parse_host_addresses(raw_object, networks, &context, &host_id)?;
    let ssh_value = parse_host_ssh(raw_object, &alias, &context)?;
    let deploy_value = raw_object
        .get(keys::DEPLOY_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let mut otti_value = parse_otti(raw_object.get(keys::OTTI_KEY), &context)?;
    derive_native_service_endpoints(
        &host_id,
        &addresses,
        raw_object.get(keys::OTTI_KEY),
        otti_value.as_mut(),
        index,
        path,
    )?;
    validate_native_service_names(&otti_value, &context, &host_id)?;
    let monitoring_value = raw_object
        .get(keys::MONITORING_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    validate_host_monitoring(&monitoring_value, &addresses, &context, &host_id)?;
    build_host_value(
        host_id,
        alias,
        raw_object,
        &context,
        HostValueParts {
            addresses,
            ssh_value,
            deploy_value,
            otti_value,
            monitoring_value,
        },
    )
}

/// Indexes normalized host documents by their id.
fn get_hosts_by_id(hosts: &[Value]) -> BTreeMap<String, Value> {
    let mut hosts_by_id: BTreeMap<String, Value> = BTreeMap::new();
    for host in hosts {
        hosts_by_id.insert(
            host.get(keys::ID_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            host.clone(),
        );
    }
    hosts_by_id
}

/// Rejects host and ssh aliases that collide with ids or each other.
fn validate_host_aliases(
    hosts: &[Value],
    hosts_by_id: &BTreeMap<String, Value>,
    path: &Path,
) -> Result<(), ConfigError> {
    for (index, host) in hosts.iter().enumerate() {
        if let Some(alias) = host.get(keys::ALIAS_KEY).and_then(Value::as_str)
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
        let Some(ssh) = host.get(keys::SSH_KEY).filter(|value| !value.is_null()) else {
            continue;
        };
        let Some(ssh_alias) = ssh.get(keys::ALIAS_KEY).and_then(Value::as_str) else {
            continue;
        };
        let ssh_alias = ssh_alias.to_string();
        require_unique(
            &mut seen_ssh_aliases,
            &ssh_alias,
            &format!("{}: $.hosts[{index}].ssh.alias", path.display()),
            "host alias",
        )?;
        let host_id = host
            .get(keys::ID_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        if hosts_by_id.contains_key(&ssh_alias) && ssh_alias != host_id {
            return Err(fail(format!(
                "{}: $.hosts[{index}].ssh.alias: `{ssh_alias}` \
                 collides with a host id",
                path.display()
            )));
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
        hosts.push(parse_host(
            raw,
            index,
            &path,
            networks,
            &mut seen_ids,
            &mut seen_aliases,
        )?);
    }
    let hosts_by_id = get_hosts_by_id(&hosts);
    validate_host_aliases(&hosts, &hosts_by_id, &path)?;
    Ok((hosts, hosts_by_id))
}

/// Returns true when a reference's first segment names a registry host.
fn first_segment_is_registry(first: &str) -> bool {
    first.contains('.') || first.contains(':') || first == keys::LOCALHOST
}

/// Returns true when an image reference names an explicit registry host.
fn image_is_registry_qualified(image: &str) -> bool {
    match image.split_once('/') {
        Some((first, _)) => first_segment_is_registry(first),
        None => false,
    }
}

/// Returns one compiled image pattern by name.
fn image_pattern(pattern: &'static str) -> &'static regex::Regex {
    let cell = match pattern {
        keys::IMAGE_REGISTRY_PATTERN => &keys::IMAGE_REGISTRY_CACHE,
        keys::IMAGE_REPOSITORY_COMPONENT_PATTERN => &keys::IMAGE_REPOSITORY_COMPONENT_CACHE,
        keys::IMAGE_TAG_PATTERN => &keys::IMAGE_TAG_CACHE,
        _ => &keys::IMAGE_DIGEST_CACHE,
    };
    cell.get_or_init(|| regex::Regex::new(pattern).expect("image pattern compiles"))
}

/// Splits the sha256 digest off an image reference, validating its shape.
fn split_image_digest(
    reference: &str,
    label: &str,
) -> Result<(String, Option<String>), ConfigError> {
    if !reference.contains('@') {
        return Ok((reference.to_string(), None));
    }
    if reference.matches('@').count() != 1 {
        return Err(fail(format!("{label} has a malformed digest")));
    }
    let (name_part, digest_part) = reference.split_once('@').expect("one @");
    if !image_pattern(keys::IMAGE_DIGEST_PATTERN).is_match(digest_part) {
        return Err(fail(format!(
            "{label} must use a sha256 digest like `@sha256:<64 hex digits>`"
        )));
    }
    Ok((name_part.to_string(), Some(digest_part.to_string())))
}

/// Splits the tag off an image reference, rejecting unpinned tags.
fn split_image_tag(reference: &str, label: &str) -> Result<(String, Option<String>), ConfigError> {
    let last_slash = reference.rfind('/');
    let colon = reference.rfind(':');
    match colon {
        Some(colon_index) if last_slash.is_none_or(|slash| colon_index > slash) => {
            let name = reference[..colon_index].to_string();
            let tag_text = &reference[colon_index + 1..];
            if tag_text.is_empty() {
                return Err(fail(format!(
                    "{label} must include an explicit tag; \
                     untagged images are not allowed"
                )));
            }
            if tag_text == keys::LOCAL_IMAGE_TAG {
                return Err(fail(format!(
                    "{label} must not use the `:local` tag; pin a registry image tag"
                )));
            }
            if tag_text == keys::LATEST_IMAGE_TAG {
                return Err(fail(format!(
                    "{label} must not use the `:latest` tag; pin a registry image tag"
                )));
            }
            if !image_pattern(keys::IMAGE_TAG_PATTERN).is_match(tag_text) {
                return Err(fail(format!("{label} has invalid tag `{tag_text}`")));
            }
            Ok((name, Some(tag_text.to_string())))
        }
        _ => Ok((reference.to_string(), None)),
    }
}

/// Returns the repository path of an image name, validating every component.
fn get_image_repository(name: &str, label: &str) -> Result<String, ConfigError> {
    let repository: String = match name.split_once('/') {
        Some((first, rest)) if first_segment_is_registry(first) => {
            if !image_pattern(keys::IMAGE_REGISTRY_PATTERN).is_match(first) {
                return Err(fail(format!("{label} has invalid registry `{first}`")));
            }
            rest.to_string()
        }
        _ => name.to_string(),
    };
    if repository.is_empty() {
        return Err(fail(format!("{label} has an empty repository path")));
    }
    for component in repository.split('/') {
        if !image_pattern(keys::IMAGE_REPOSITORY_COMPONENT_PATTERN).is_match(component) {
            return Err(fail(format!(
                "{label} has invalid repository path `{repository}`"
            )));
        }
    }
    Ok(repository)
}

/// Returns true when the instance declares a forge registry.
fn instance_has_forge_registry(instance: &Value) -> bool {
    instance
        .get(keys::FORGE_KEY)
        .and_then(Value::as_object)
        .and_then(|forge| forge.get(keys::REGISTRY_KEY))
        .is_some_and(|value| !value.is_null())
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
    let (reference, digest) = split_image_digest(image, &label)?;
    let (name, tag) = split_image_tag(&reference, &label)?;
    if digest.is_none() && tag.is_none() {
        return Err(fail(format!(
            "{label} must include an explicit tag; untagged images are not allowed"
        )));
    }
    if name.is_empty() {
        return Err(fail(format!("{label} has an empty repository path")));
    }
    get_image_repository(&name, &label)?;
    if !image_is_registry_qualified(image) && !instance_has_forge_registry(instance) {
        return Err(fail(format!(
            "{label} is not registry-qualified and instance.yaml has no forge.registry"
        )));
    }
    Ok(())
}

/// Lists the workload files of the workloads directory in file name order.
fn get_workload_paths(directory: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    if !directory.is_dir() {
        return Err(fail(format!(
            "{}: missing workloads directory",
            directory.display()
        )));
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(directory)
        .map_err(|error| fail(format!("{}: {error}", directory.display())))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext == keys::YAML_EXTENSION)
                && path.is_file()
        })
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
    Ok(paths)
}

/// Rejects a workload whose env sets IMAGE instead of the top-level field.
fn validate_workload_env(
    env_value: &Value,
    context: &str,
    project: &str,
) -> Result<(), ConfigError> {
    if let Some(env_object) = env_value.as_object()
        && env_object.contains_key(keys::IMAGE_ENVIRONMENT_KEY)
    {
        return Err(fail(format!(
            "{context}: $.env.IMAGE: workload `{project}` must not set \
             IMAGE in env; set the top-level `image:` field instead"
        )));
    }
    Ok(())
}

/// Rejects workload host and build_on references to unknown or undeployable hosts.
fn validate_workload_hosts(
    document_object: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
    context: &str,
    project: &str,
) -> Result<(String, Option<String>), ConfigError> {
    let build_on = get_optional_string_field(document_object, keys::BUILD_ON_KEY);
    let host_field = get_string_field(document_object, keys::HOST_KEY, context)?;
    for (field, host_id) in [
        (keys::HOST_KEY, Some(host_field.as_str())),
        (keys::BUILD_ON_KEY, build_on.as_deref()),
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
        if host.get(keys::DEPLOY_KEY).is_none_or(Value::is_null) {
            let kind = match field {
                keys::HOST_KEY => keys::HOST_KEY,
                _ => keys::BUILD_ON_HOST_LABEL,
            };
            return Err(fail(format!(
                "{context}: $.{field}: workload `{project}` {kind} \
                 `{host_id}` has no deploy configuration"
            )));
        }
    }
    Ok((host_field, build_on))
}

/// Normalizes the scrape block of one workload, when it has one.
fn parse_workload_scrape(
    document_object: &Map<String, Value>,
    context: &str,
) -> Result<Value, ConfigError> {
    match document_object.get(keys::SCRAPE_KEY) {
        Some(scrape) if !scrape.is_null() => {
            let scrape_object = get_object(scrape, context)?;
            let mut normalized = Map::new();
            normalized.insert(
                keys::JOB_KEY.to_string(),
                get_field(scrape_object, keys::JOB_KEY, context)?.clone(),
            );
            normalized.insert(
                keys::PORT_KEY.to_string(),
                get_field(scrape_object, keys::PORT_KEY, context)?.clone(),
            );
            normalized.insert(
                keys::LABELS_KEY.to_string(),
                get_labels_object_value(scrape_object),
            );
            Ok(Value::Object(normalized))
        }
        _ => Ok(Value::Null),
    }
}

/// The normalized field values written back into one workload document.
struct WorkloadFieldValues {
    env_value: Value,
    image: Option<String>,
    build_on: Option<String>,
    scrape_value: Value,
}

/// Writes the normalized fields back into one workload document.
fn normalize_workload_document(
    document: &mut Value,
    document_object: &Map<String, Value>,
    context: &str,
    values: WorkloadFieldValues,
) -> Result<(), ConfigError> {
    let object = get_object_mut(document, context)?;
    object.remove(keys::FORMAT_KEY);
    object.insert(
        keys::BUILD_ON_KEY.to_string(),
        values.build_on.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert(
        keys::IMAGE_KEY.to_string(),
        values.image.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert(
        keys::MODE_KEY.to_string(),
        document_object
            .get(keys::MODE_KEY)
            .cloned()
            .unwrap_or_else(|| Value::String(keys::WORKLOAD_MODE_PIPELINE.to_string())),
    );
    object.insert(
        keys::REASON_KEY.to_string(),
        document_object
            .get(keys::REASON_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    object.insert(
        keys::WORKFLOW_KEY.to_string(),
        document_object
            .get(keys::WORKFLOW_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    object.insert(keys::ENV_KEY.to_string(), values.env_value);
    object.insert(keys::SCRAPE_KEY.to_string(), values.scrape_value);
    Ok(())
}

/// Loads and normalizes one workload file under its project name.
fn load_workload(
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    instance: &Value,
    project_pattern: &regex::Regex,
) -> Result<(String, Value), ConfigError> {
    let project = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !project_pattern.is_match(&project) {
        return Err(fail(format!(
            "{}: workload file `{}` must be a lowercase identifier",
            path.display(),
            path.file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default()
        )));
    }
    let mut document = load_checked_document(path, keys::SCHEMA_WORKLOAD)?;
    let context = path.display().to_string();
    let env_value = document
        .get(keys::ENV_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    validate_workload_env(&env_value, &context, &project)?;
    let image = get_optional_string_field(get_object(&document, &context)?, keys::IMAGE_KEY);
    if let Some(image_text) = &image {
        validate_workload_image(instance, image_text, path, &project)?;
    }
    let document_object = get_object(&document.clone(), &context)?.clone();
    let (_host_field, build_on) =
        validate_workload_hosts(&document_object, hosts_by_id, &context, &project)?;
    let scrape_value = parse_workload_scrape(&document_object, &context)?;
    normalize_workload_document(
        &mut document,
        &document_object,
        &context,
        WorkloadFieldValues {
            env_value,
            image,
            build_on,
            scrape_value,
        },
    )?;
    Ok((project, document))
}

/// Loads, validates and normalizes `config/workloads/*.yaml`.
fn load_workloads(
    config_directory: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    instance: &Value,
) -> Result<BTreeMap<String, Value>, ConfigError> {
    let directory = config_directory.join(keys::WORKLOADS_DIRECTORY);
    let paths = get_workload_paths(&directory)?;
    let project_pattern = regex::Regex::new(keys::PROJECT_NAME_PATTERN).expect("project pattern");
    let mut workloads = BTreeMap::new();
    for path in paths {
        let (project, document) = load_workload(&path, hosts_by_id, instance, &project_pattern)?;
        workloads.insert(project, document);
    }
    Ok(workloads)
}

/// Shared inputs and seen sets for parsing one routes document.
struct RouteParseState<'a> {
    zone: &'a str,
    portal_host: String,
    portal: bool,
    reserved_labels: HashSet<String>,
    hostname_pattern: &'a regex::Regex,
    hosts_by_id: &'a BTreeMap<String, Value>,
    workloads: &'a BTreeMap<String, Value>,
    seen_hostnames: HashSet<String>,
    seen_names: HashSet<String>,
    seen_compose_services: HashSet<(String, String)>,
    management_routes: usize,
}

/// Validates the hostname of one route and claims it as seen.
fn validate_route_hostname(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
) -> Result<String, ConfigError> {
    let hostname = get_string_field(raw_object, keys::HOSTNAME_KEY, prefix)?;
    let (label, suffix) = hostname.split_once('.').unwrap_or((hostname.as_str(), ""));
    if !hostname.contains('.') || suffix != state.zone || !state.hostname_pattern.is_match(label) {
        return Err(fail(format!(
            "{prefix}.hostname: route `{hostname}`: hostname must be \
             one label under zone `{}`",
            state.zone
        )));
    }
    if hostname == state.portal_host {
        return Err(fail(format!(
            "{prefix}.hostname: route hostname `{hostname}` is reserved"
        )));
    }
    if state.reserved_labels.contains(label) {
        return Err(fail(format!(
            "{prefix}.hostname: route hostname `{hostname}` is reserved \
             by reserved_hostnames"
        )));
    }
    require_unique(
        &mut state.seen_hostnames,
        &hostname,
        &format!("{prefix}.hostname"),
        "route hostname",
    )?;
    Ok(hostname)
}

/// Returns the name of one route, claiming it as seen when it has one.
fn get_route_name(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
) -> Result<Option<String>, ConfigError> {
    let name = get_optional_string_field(raw_object, keys::NAME_KEY);
    if let Some(route_name) = &name {
        require_unique(
            &mut state.seen_names,
            route_name,
            &format!("{prefix}.name"),
            "route name",
        )?;
    }
    Ok(name)
}

/// The validated access fields of one route.
struct RouteAccessValues {
    via: String,
    bypass_paths: Vec<Value>,
    allow_groups: Vec<Value>,
}

/// Rejects a second traefik_management route and its access violations.
fn validate_traefik_management_route(
    state: &mut RouteParseState,
    prefix: &str,
    hostname: &str,
    access: &str,
    bypass_paths: &[Value],
) -> Result<(), ConfigError> {
    state.management_routes += 1;
    if state.management_routes > 1 {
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
    Ok(())
}

/// Validates the via, access and group fields of one route.
fn validate_route_access(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
) -> Result<RouteAccessValues, ConfigError> {
    let via = get_string_field(raw_object, keys::VIA_KEY, prefix)?;
    let access = get_string_field(raw_object, keys::ACCESS_KEY, prefix)?;
    let bypass_paths: Vec<Value> =
        get_optional_array_field(raw_object, keys::MFA_BYPASS_PATHS_KEY).to_vec();
    if access == keys::ACCESS_BROWSER_MFA && !state.portal {
        return Err(fail(format!(
            "{prefix}.access: route `{hostname}` browser-mfa \
             requires the login portal"
        )));
    }
    if via == keys::VIA_TRAEFIK_MANAGEMENT {
        validate_traefik_management_route(state, prefix, hostname, &access, &bypass_paths)?;
    }
    let allow_groups: Vec<Value> =
        get_optional_array_field(raw_object, keys::ALLOW_GROUPS_KEY).to_vec();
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
    Ok(RouteAccessValues {
        via,
        bypass_paths,
        allow_groups,
    })
}

/// Builds the normalized target block of one route.
fn build_route_target_value(
    target_object: &Map<String, Value>,
    target_host: String,
    target_path: Value,
    prefix: &str,
) -> Result<Value, ConfigError> {
    let mut target = Map::new();
    target.insert(keys::HOST_KEY.to_string(), Value::String(target_host));
    target.insert(
        keys::PORT_KEY.to_string(),
        get_field(target_object, keys::PORT_KEY, prefix)?.clone(),
    );
    target.insert(
        keys::SCHEME_KEY.to_string(),
        target_object
            .get(keys::SCHEME_KEY)
            .cloned()
            .unwrap_or_else(|| Value::String(keys::DEFAULT_TARGET_SCHEME.to_string())),
    );
    target.insert(keys::PATH_KEY.to_string(), target_path);
    Ok(Value::Object(target))
}

/// Rejects a fixed Traefik file name claimed by a named route.
fn validate_traefik_file_name(
    prefix: &str,
    hostname: &str,
    name: &Option<String>,
) -> Result<(), ConfigError> {
    if name
        .as_deref()
        .is_some_and(|route_name| keys::RESERVED_TRAEFIK_FILE_NAMES.contains(&route_name))
    {
        return Err(fail(format!(
            "{prefix}.name: route `{hostname}` fixed Traefik file \
             name `{}` is reserved",
            name.as_deref().unwrap_or_default()
        )));
    }
    Ok(())
}

/// Parses the target block of one route, when it has one.
fn parse_route_target(
    state: &RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
    via: &str,
    name: &Option<String>,
) -> Result<Value, ConfigError> {
    let Some(target_raw) = raw_object
        .get(keys::TARGET_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let target_object = get_object(target_raw, prefix)?;
    let target_host = get_string_field(target_object, keys::HOST_KEY, prefix)?;
    let Some(target_host_value) = state.hosts_by_id.get(&target_host) else {
        return Err(fail(format!(
            "{prefix}.target.host: route `{hostname}` target \
             references unknown host `{target_host}`"
        )));
    };
    if !host_has_address(target_host_value, keys::MESH_KEY) {
        return Err(fail(format!(
            "{prefix}.target.host: route `{hostname}`: target host \
             `{target_host}` has no mesh address"
        )));
    }
    let target_path = target_object
        .get(keys::PATH_KEY)
        .cloned()
        .unwrap_or(Value::Null);
    if via == keys::VIA_TRAEFIK && !target_path.is_null() && target_path.as_str() != Some("/") {
        return Err(fail(format!(
            "{prefix}.target.path: route `{hostname}` Traefik target \
             must be an HTTP(S) origin without a path"
        )));
    }
    let target_value = build_route_target_value(target_object, target_host, target_path, prefix)?;
    if via == keys::VIA_TRAEFIK {
        validate_traefik_file_name(prefix, hostname, name)?;
    }
    Ok(target_value)
}

/// Parses the compose block of one route, when it has one.
fn parse_route_compose(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
) -> Result<Value, ConfigError> {
    let Some(compose_raw) = raw_object
        .get(keys::COMPOSE_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let compose_object = get_object(compose_raw, prefix)?;
    let project = get_string_field(compose_object, keys::PROJECT_KEY, prefix)?;
    let Some(workload) = state.workloads.get(&project) else {
        return Err(fail(format!(
            "{prefix}.compose.project: route `{hostname}` compose \
             references unknown workload `{project}`"
        )));
    };
    let workload_host_id = workload
        .get(keys::HOST_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let workload_host = state
        .hosts_by_id
        .get(&workload_host_id)
        .expect("workload host validated during workload load");
    if !host_has_address(workload_host, keys::MESH_KEY) {
        return Err(fail(format!(
            "{prefix}.compose.project: route `{hostname}`: target \
             host `{workload_host_id}` has no mesh address"
        )));
    }
    let service = get_string_field(compose_object, keys::SERVICE_KEY, prefix)?;
    if !state
        .seen_compose_services
        .insert((project.clone(), service.clone()))
    {
        return Err(fail(format!(
            "{prefix}.compose.service: duplicate compose service \
             `{project}/{service}`"
        )));
    }
    Ok(Value::Object(compose_object.clone()))
}

/// Parses the workload block of one route, when it has one.
fn parse_route_workload(
    state: &RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
    compose_value: &Value,
    target_value: &Value,
) -> Result<Value, ConfigError> {
    let Some(workload_raw) = raw_object
        .get(keys::WORKLOAD_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let workload_object = get_object(workload_raw, prefix)?;
    if !compose_value.is_null() || target_value.is_null() {
        return Err(fail(format!(
            "{prefix}.workload: route `{hostname}` workload requires \
             a fixed target and no compose block"
        )));
    }
    let workload_project = get_string_field(workload_object, keys::PROJECT_KEY, prefix)?;
    if !state.workloads.contains_key(&workload_project) {
        return Err(fail(format!(
            "{prefix}.workload.project: route `{hostname}` workload \
             references unknown workload `{workload_project}`"
        )));
    }
    Ok(Value::Object(workload_object.clone()))
}

/// The compose, target and workload blocks of one normalized route.
struct RouteBlockValues {
    compose_value: Value,
    target_value: Value,
    workload_value: Value,
}

/// Fills the pass-through fields of a route with their defaults.
fn insert_route_passthrough_fields(route: &mut Map<String, Value>) {
    route.insert(
        keys::PROBE_SERVICE_KEY.to_string(),
        route
            .get(keys::PROBE_SERVICE_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    route.insert(
        keys::NATIVE_REASON_KEY.to_string(),
        route
            .get(keys::NATIVE_REASON_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    route.insert(
        keys::PROBE_PATH_KEY.to_string(),
        route
            .get(keys::PROBE_PATH_KEY)
            .cloned()
            .unwrap_or_else(|| Value::String(keys::DEFAULT_PROBE_PATH.to_string())),
    );
    route.insert(
        keys::LABEL_KEY.to_string(),
        route.get(keys::LABEL_KEY).cloned().unwrap_or(Value::Null),
    );
    route.insert(
        keys::NOTE_KEY.to_string(),
        route.get(keys::NOTE_KEY).cloned().unwrap_or(Value::Null),
    );
}

/// Builds the normalized document of one route from its parsed parts.
fn build_route_value(
    mut route: Map<String, Value>,
    name: Option<String>,
    bypass_paths: Vec<Value>,
    allow_groups: Vec<Value>,
    probe_module: Option<String>,
    blocks: RouteBlockValues,
) -> Value {
    route.insert(
        keys::NAME_KEY.to_string(),
        name.map(Value::String).unwrap_or(Value::Null),
    );
    route.insert(keys::COMPOSE_KEY.to_string(), blocks.compose_value);
    route.insert(keys::TARGET_KEY.to_string(), blocks.target_value);
    insert_route_passthrough_fields(&mut route);
    route.insert(
        keys::MFA_BYPASS_PATHS_KEY.to_string(),
        Value::Array(bypass_paths),
    );
    route.insert(
        keys::ALLOW_GROUPS_KEY.to_string(),
        Value::Array(allow_groups),
    );
    route.insert(
        keys::PROBE_MODULE_KEY.to_string(),
        probe_module.map(Value::String).unwrap_or(Value::Null),
    );
    route.insert(keys::WORKLOAD_KEY.to_string(), blocks.workload_value);
    Value::Object(route)
}

/// Parses one route entry into its normalized document.
fn parse_route_entry(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
) -> Result<Value, ConfigError> {
    let hostname = validate_route_hostname(state, raw_object, prefix)?;
    let name = get_route_name(state, raw_object, prefix)?;
    let access_values = validate_route_access(state, raw_object, prefix, &hostname)?;
    let target_value = parse_route_target(
        state,
        raw_object,
        prefix,
        &hostname,
        &access_values.via,
        &name,
    )?;
    let compose_value = parse_route_compose(state, raw_object, prefix, &hostname)?;
    let workload_value = parse_route_workload(
        state,
        raw_object,
        prefix,
        &hostname,
        &compose_value,
        &target_value,
    )?;
    let probe_module = get_optional_string_field(raw_object, keys::PROBE_MODULE_KEY);
    if probe_module.as_deref() == Some(keys::MODULE_TCP_CONNECT) {
        return Err(fail(format!(
            "{prefix}.probe_module: route `{hostname}` probe module \
             must be an HTTP module"
        )));
    }
    Ok(build_route_value(
        raw_object.clone(),
        name,
        access_values.bypass_paths,
        access_values.allow_groups,
        probe_module,
        RouteBlockValues {
            compose_value,
            target_value,
            workload_value,
        },
    ))
}

/// Returns the routes a protected entry references and that match its hostname.
fn get_protected_route_matches<'a>(
    routes: &'a [Value],
    entry_route: &str,
    entry_hostname: &Option<String>,
    prefix: &str,
) -> Result<Vec<&'a Value>, ConfigError> {
    let references: Vec<&Value> = routes
        .iter()
        .filter(|route| {
            route.get(keys::NAME_KEY).and_then(Value::as_str) == Some(entry_route)
                || get_route_compose_project(route) == Some(entry_route)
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
                    .get(keys::HOSTNAME_KEY)
                    .and_then(Value::as_str)
                    .map(|hostname| hostname.split('.').next().unwrap_or_default())
                    == entry_hostname.as_deref()
        })
        .collect();
    if matches.is_empty() {
        let hostname = references[0]
            .get(keys::HOSTNAME_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return Err(fail(format!(
            "{prefix}.hostname: protected route `{hostname}` \
             requires hostname label `{}`",
            entry_hostname.as_deref().unwrap_or_default()
        )));
    }
    Ok(matches)
}

/// Rejects a matched route whose target disagrees with a protected entry.
fn validate_protected_route_target(
    route: &Value,
    prefix: &str,
    hostname: &str,
    target: &Value,
) -> Result<(), ConfigError> {
    let required_host = target
        .get(keys::HOST_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let required_port = target.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null);
    let route_target = route.get(keys::TARGET_KEY).filter(|value| !value.is_null());
    let matches_target = route_target.is_some_and(|actual| {
        actual.get(keys::HOST_KEY).and_then(Value::as_str) == Some(required_host)
            && actual.get(keys::PORT_KEY) == Some(&required_port)
    });
    if !matches_target {
        return Err(fail(format!(
            "{prefix}.target: protected route `{hostname}` \
             requires target `{required_host}:{required_port}`"
        )));
    }
    Ok(())
}

/// Rejects a matched route that disagrees with a protected entry.
fn validate_protected_route_match(
    route: &Value,
    prefix: &str,
    required_via: &Option<String>,
    required_access: &Option<String>,
    entry_allow_bypass: bool,
    target: &Option<Value>,
) -> Result<(), ConfigError> {
    let hostname = route
        .get(keys::HOSTNAME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if let Some(required_via) = required_via
        && route.get(keys::VIA_KEY).and_then(Value::as_str) != Some(required_via.as_str())
    {
        return Err(fail(format!(
            "{prefix}.via: protected route `{hostname}` \
             requires via `{required_via}`"
        )));
    }
    if let Some(required_access) = required_access
        && route.get(keys::ACCESS_KEY).and_then(Value::as_str) != Some(required_access.as_str())
    {
        return Err(fail(format!(
            "{prefix}.access: protected route `{hostname}` \
             requires access `{required_access}`"
        )));
    }
    let route_bypass = route
        .get(keys::MFA_BYPASS_PATHS_KEY)
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    if !entry_allow_bypass && route_bypass {
        return Err(fail(format!(
            "{prefix}.allow_mfa_bypass: protected route `{hostname}` \
             forbids mfa_bypass_paths"
        )));
    }
    if let Some(required_target) = target {
        validate_protected_route_target(route, prefix, &hostname, required_target)?;
    }
    Ok(())
}

/// Builds the normalized document of one protected route entry.
fn build_protected_route_value(
    entry_route: String,
    entry_hostname: Option<String>,
    entry_via: Option<String>,
    entry_access: Option<String>,
    entry_allow_bypass: bool,
    target: Option<Value>,
) -> Value {
    let mut entry = Map::new();
    entry.insert(keys::ROUTE_KEY.to_string(), Value::String(entry_route));
    entry.insert(
        keys::HOSTNAME_KEY.to_string(),
        entry_hostname.map(Value::String).unwrap_or(Value::Null),
    );
    entry.insert(
        keys::VIA_KEY.to_string(),
        entry_via.map(Value::String).unwrap_or(Value::Null),
    );
    entry.insert(
        keys::ACCESS_KEY.to_string(),
        entry_access.map(Value::String).unwrap_or(Value::Null),
    );
    entry.insert(
        keys::ALLOW_MFA_BYPASS_KEY.to_string(),
        Value::Bool(entry_allow_bypass),
    );
    entry.insert(keys::TARGET_KEY.to_string(), target.unwrap_or(Value::Null));
    Value::Object(entry)
}

/// Rejects a protected entry whose target host is unknown.
fn validate_protected_target_host(
    raw_object: &Map<String, Value>,
    target: &Option<Value>,
    hosts_by_id: &BTreeMap<String, Value>,
    prefix: &str,
) -> Result<(), ConfigError> {
    if let Some(target_value) = target {
        let target_host = target_value
            .get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !hosts_by_id.contains_key(target_host) {
            return Err(fail(format!(
                "{prefix}.target.host: protected route `{}` target \\
                 references unknown host `{target_host}`",
                raw_object
                    .get(keys::ROUTE_KEY)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            )));
        }
    }
    Ok(())
}

/// Parses one protected route entry into its normalized document.
fn parse_protected_route(
    raw: &Value,
    index: usize,
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: &[Value],
) -> Result<Value, ConfigError> {
    let prefix = format!("{}: $.protected_routes[{index}]", path.display());
    let raw_object = get_object(raw, &prefix)?;
    let target = raw_object
        .get(keys::TARGET_KEY)
        .filter(|value| !value.is_null())
        .cloned();
    validate_protected_target_host(raw_object, &target, hosts_by_id, &prefix)?;
    let entry_route = get_string_field(raw_object, keys::ROUTE_KEY, &prefix)?;
    let entry_hostname = get_optional_string_field(raw_object, keys::HOSTNAME_KEY);
    let entry_via = get_optional_string_field(raw_object, keys::VIA_KEY);
    let entry_access = get_optional_string_field(raw_object, keys::ACCESS_KEY);
    let entry_allow_bypass = raw_object
        .get(keys::ALLOW_MFA_BYPASS_KEY)
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let matches = get_protected_route_matches(routes, &entry_route, &entry_hostname, &prefix)?;
    for route in &matches {
        validate_protected_route_match(
            route,
            &prefix,
            &entry_via,
            &entry_access,
            entry_allow_bypass,
            &target,
        )?;
    }
    Ok(build_protected_route_value(
        entry_route,
        entry_hostname,
        entry_via,
        entry_access,
        entry_allow_bypass,
        target,
    ))
}

/// Parses every protected route entry of a routes document.
fn parse_protected_routes(
    document_object: &Map<String, Value>,
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: &[Value],
) -> Result<Vec<Value>, ConfigError> {
    let mut protected_routes: Vec<Value> = Vec::new();
    for (index, raw) in get_optional_array_field(document_object, keys::PROTECTED_ROUTES_KEY)
        .iter()
        .enumerate()
    {
        protected_routes.push(parse_protected_route(
            raw,
            index,
            path,
            hosts_by_id,
            routes,
        )?);
    }
    Ok(protected_routes)
}

/// Parses one OIDC client entry into its normalized document.
fn parse_oidc_client(
    raw: &Value,
    index: usize,
    path: &Path,
    route_by_name: &BTreeMap<String, Value>,
    seen_client_ids: &mut HashSet<String>,
) -> Result<Value, ConfigError> {
    let prefix = format!("{}: $.oidc_clients[{index}]", path.display());
    let mut client = get_object(raw, &prefix)?.clone();
    let client_id = get_string_field(&client, keys::ID_KEY, &prefix)?;
    require_unique(
        seen_client_ids,
        &client_id,
        &format!("{prefix}.id"),
        "OIDC client id",
    )?;
    let route_name = get_string_field(&client, keys::ROUTE_KEY, &prefix)?;
    if !route_by_name.contains_key(&route_name) {
        return Err(fail(format!(
            "{prefix}.route: OIDC client `{client_id}` references \
             unknown route `{route_name}`"
        )));
    }
    client.insert(
        keys::ALLOW_GROUPS_KEY.to_string(),
        Value::Array(get_optional_array_field(&client.clone(), keys::ALLOW_GROUPS_KEY).to_vec()),
    );
    Ok(Value::Object(client))
}

/// Parses every OIDC client entry of a routes document.
fn parse_oidc_clients(
    document_object: &Map<String, Value>,
    path: &Path,
    route_by_name: &BTreeMap<String, Value>,
    seen_client_ids: &mut HashSet<String>,
) -> Result<Vec<Value>, ConfigError> {
    let mut oidc_clients: Vec<Value> = Vec::new();
    for (index, raw) in get_optional_array_field(document_object, keys::OIDC_CLIENTS_KEY)
        .iter()
        .enumerate()
    {
        oidc_clients.push(parse_oidc_client(
            raw,
            index,
            path,
            route_by_name,
            seen_client_ids,
        )?);
    }
    Ok(oidc_clients)
}

/// Builds the normalized routes document from its parsed parts.
fn build_routes_document(
    document_object: &Map<String, Value>,
    portal: bool,
    reserved_labels: HashSet<String>,
    oidc_clients: Vec<Value>,
    protected_routes: Vec<Value>,
    routes: Vec<Value>,
) -> Result<Value, ConfigError> {
    let mut normalized = Map::new();
    normalized.insert(keys::PORTAL_KEY.to_string(), Value::Bool(portal));
    normalized.insert(
        keys::METRICS_KEY.to_string(),
        document_object
            .get(keys::METRICS_KEY)
            .cloned()
            .unwrap_or(Value::Bool(false)),
    );
    normalized.insert(
        keys::SESSION_COOKIE_KEY.to_string(),
        get_field(document_object, keys::SESSION_COOKIE_KEY, "routes document")?.clone(),
    );
    normalized.insert(
        keys::TRAEFIK_LABEL_KEY.to_string(),
        get_field(document_object, keys::TRAEFIK_LABEL_KEY, "routes document")?.clone(),
    );
    normalized.insert(
        keys::WILDCARD_CERT_KEY.to_string(),
        document_object
            .get(keys::WILDCARD_CERT_KEY)
            .cloned()
            .unwrap_or(Value::Bool(false)),
    );
    let mut reserved: Vec<String> = reserved_labels.into_iter().collect();
    reserved.sort();
    normalized.insert(
        keys::RESERVED_HOSTNAMES_KEY.to_string(),
        Value::Array(reserved.into_iter().map(Value::String).collect()),
    );
    normalized.insert(
        keys::OIDC_CLIENTS_KEY.to_string(),
        Value::Array(oidc_clients),
    );
    normalized.insert(
        keys::PROTECTED_ROUTES_KEY.to_string(),
        Value::Array(protected_routes),
    );
    normalized.insert(keys::ROUTES_KEY.to_string(), Value::Array(routes));
    Ok(Value::Object(normalized))
}

/// Rejects a routes document when the instance lacks a required field.
fn validate_instance_for_routes(
    instance_object: &Map<String, Value>,
    path: &Path,
) -> Result<(), ConfigError> {
    for required_field in [keys::ZONE_KEY, keys::OWNER_KEY] {
        if !instance_object.contains_key(required_field) {
            return Err(fail(format!(
                "{}: routes.yaml requires instance.yaml `{required_field}`",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Returns the reserved hostname labels declared by a routes document.
fn get_reserved_labels(document_object: &Map<String, Value>) -> HashSet<String> {
    get_optional_array_field(document_object, keys::RESERVED_HOSTNAMES_KEY)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// Parses every route entry of a routes document.
fn parse_route_entries(
    state: &mut RouteParseState,
    document_object: &Map<String, Value>,
    path: &Path,
) -> Result<Vec<Value>, ConfigError> {
    let mut routes: Vec<Value> = Vec::new();
    for (index, raw) in get_array_field(document_object, keys::ROUTES_KEY, "routes document")?
        .iter()
        .enumerate()
    {
        let prefix = format!("{}: $.routes[{index}]", path.display());
        let raw_object = get_object(raw, &prefix)?.clone();
        routes.push(parse_route_entry(state, &raw_object, &prefix)?);
    }
    Ok(routes)
}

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
    validate_instance_for_routes(instance_object, &path)?;
    let document = load_checked_document(&path, keys::SCHEMA_ROUTES)?;
    let document_object = get_object(&document, "routes document")?;
    let zone = get_string_field(instance_object, keys::ZONE_KEY, "instance document")?;
    let reserved_labels = get_reserved_labels(document_object);
    let portal = document_object
        .get(keys::PORTAL_KEY)
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let hostname_pattern =
        regex::Regex::new(keys::HOSTNAME_LABEL_PATTERN).expect("hostname pattern");
    let mut state = RouteParseState {
        zone: &zone,
        portal_host: format!("login.{zone}"),
        portal,
        reserved_labels,
        hostname_pattern: &hostname_pattern,
        hosts_by_id,
        workloads,
        seen_hostnames: HashSet::new(),
        seen_names: HashSet::new(),
        seen_compose_services: HashSet::new(),
        management_routes: 0,
    };
    let routes = parse_route_entries(&mut state, document_object, &path)?;
    let protected_routes = parse_protected_routes(document_object, &path, hosts_by_id, &routes)?;
    let route_by_name = get_routes_by_name(&routes);
    let mut seen_client_ids: HashSet<String> = HashSet::new();
    let oidc_clients =
        parse_oidc_clients(document_object, &path, &route_by_name, &mut seen_client_ids)?;
    let reserved_labels = state.reserved_labels;
    build_routes_document(
        document_object,
        portal,
        reserved_labels,
        oidc_clients,
        protected_routes,
        routes,
    )
    .map(Some)
}

/// Selects the IP for a local probe from a host.
fn resolve_probe_address(
    host: &Value,
    explicit_address: Option<&str>,
) -> Result<String, ConfigError> {
    let addresses = host
        .get(keys::ADDRESSES_KEY)
        .and_then(Value::as_object)
        .ok_or_else(|| fail("probe: host has no addresses"))?;
    let selected = match explicit_address {
        Some(key) => addresses.get(key),
        None => addresses
            .get(keys::LAN_KEY)
            .or_else(|| addresses.get(keys::MESH_KEY)),
    };
    selected
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| fail("probe: host has no probe address"))
}

/// Builds one local probe's target string from its host and definition.
fn local_probe_target(host: Option<&Value>, probe: &Value) -> Result<String, ConfigError> {
    if let Some(internal) = probe
        .get(keys::INTERNAL_TARGET_KEY)
        .filter(|value| !value.is_null())
    {
        return Ok(internal.as_str().unwrap_or_default().to_string());
    }
    let host = host.ok_or_else(|| fail("local probe has no host"))?;
    let explicit = probe.get(keys::ADDRESS_KEY).and_then(Value::as_str);
    let ip = resolve_probe_address(host, explicit)?;
    let module = probe
        .get(keys::MODULE_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    if module == keys::MODULE_TCP_CONNECT {
        let port = probe.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null);
        return Ok(format!("{ip}:{port}"));
    }
    let port_suffix = match probe.get(keys::PORT_KEY) {
        Some(port) if !port.is_null() => format!(":{port}"),
        _ => String::new(),
    };
    let scheme = probe
        .get(keys::SCHEME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let path_value = probe
        .get(keys::PATH_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(format!("{scheme}://{ip}{port_suffix}{path_value}"))
}

/// Returns the route documents of a routes document, or an empty slice.
fn get_route_documents(routes: &Value) -> &[Value] {
    routes
        .get(keys::ROUTES_KEY)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Returns the compose project named by a route, when it has one.
pub(crate) fn get_route_compose_project(route: &Value) -> Option<&str> {
    route
        .get(keys::COMPOSE_KEY)
        .and_then(|compose| compose.get(keys::PROJECT_KEY))
        .and_then(Value::as_str)
}

/// Returns the workload project named by a route, when it has one.
pub(crate) fn get_route_workload_project(route: &Value) -> Option<&str> {
    route
        .get(keys::WORKLOAD_KEY)
        .and_then(|workload| workload.get(keys::PROJECT_KEY))
        .and_then(Value::as_str)
}

/// Indexes route documents by their `name`, when they have one.
fn get_routes_by_name(routes: &[Value]) -> BTreeMap<String, Value> {
    let mut by_name = BTreeMap::new();
    for route in routes {
        if let Some(name) = route.get(keys::NAME_KEY).and_then(Value::as_str) {
            by_name.insert(name.to_string(), route.clone());
        }
    }
    by_name
}

/// Maps route names and compose projects to their route definitions.
fn build_route_probe_lookup(routes: Option<&Value>) -> BTreeMap<String, Value> {
    let mut lookup = BTreeMap::new();
    let Some(routes) = routes else {
        return lookup;
    };
    for route in get_route_documents(routes) {
        if let Some(name) = route.get(keys::NAME_KEY).and_then(Value::as_str) {
            lookup.insert(name.to_string(), route.clone());
        }
        if let Some(project) = get_route_compose_project(route) {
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
    if let Some(compose) = route
        .get(keys::COMPOSE_KEY)
        .filter(|value| !value.is_null())
    {
        let project = get_route_compose_project(route)
            .unwrap_or_default()
            .to_string();
        let host = workloads
            .get(&project)
            .and_then(|workload| workload.get(keys::HOST_KEY))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return Ok((
            host,
            compose.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null),
        ));
    }
    let Some(target) = route.get(keys::TARGET_KEY).filter(|value| !value.is_null()) else {
        let name = route
            .get(keys::NAME_KEY)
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
            .get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        target.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null),
    ))
}

/// Returns true when a host document carries the given address key.
fn host_has_address(host: &Value, address_key: &str) -> bool {
    host.get(keys::ADDRESSES_KEY)
        .and_then(Value::as_object)
        .is_some_and(|addresses| addresses.contains_key(address_key))
}

/// Builds the normalized probe for a probe with an internal target.
fn parse_internal_target_probe(probe: &Map<String, Value>) -> Option<Value> {
    let internal_target = probe
        .get(keys::INTERNAL_TARGET_KEY)
        .filter(|value| !value.is_null())
        .cloned()?;
    let module = probe
        .get(keys::MODULE_KEY)
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| keys::MODULE_HTTP_2XX.to_string());
    let mut probe = probe.clone();
    probe.insert(keys::HOST_KEY.to_string(), Value::Null);
    probe.insert(keys::PORT_KEY.to_string(), Value::Null);
    probe.insert(keys::SCHEME_KEY.to_string(), Value::Null);
    probe.insert(keys::PATH_KEY.to_string(), Value::Null);
    probe.insert(keys::ADDRESS_KEY.to_string(), Value::Null);
    probe.insert(keys::MODULE_KEY.to_string(), Value::String(module));
    probe.insert(keys::INTERNAL_TARGET_KEY.to_string(), internal_target);
    probe.insert(keys::ROUTE_KEY.to_string(), Value::Null);
    Some(Value::Object(probe))
}

/// Resolves the host, port and module of a probe that references a route.
fn resolve_route_probe_target(
    probe: &Map<String, Value>,
    route_key_text: &str,
    prefix: &str,
    service: &str,
    lookup: &BTreeMap<String, Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<(String, Value, String), ConfigError> {
    let route = lookup.get(route_key_text).ok_or_else(|| {
        fail(format!(
            "{prefix}.route: probe `{service}` references \
             unknown route `{route_key_text}`"
        ))
    })?;
    let (route_host, route_port) = route_probe_host_port(route, workloads)?;
    let port = probe
        .get(keys::PORT_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(route_port);
    let module = get_optional_string_field(probe, keys::MODULE_KEY).unwrap_or_else(|| {
        route
            .get(keys::PROBE_MODULE_KEY)
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| keys::MODULE_HTTP_2XX.to_string())
    });
    Ok((route_host, port, module))
}

/// Rejects a probe whose address selection the host cannot serve.
fn validate_probe_address(
    host: &Value,
    explicit_address: &Option<String>,
    prefix: &str,
    service: &str,
    host_id: &str,
) -> Result<(), ConfigError> {
    match explicit_address {
        Some(explicit) => {
            if !host_has_address(host, explicit) {
                return Err(fail(format!(
                    "{prefix}.address: probe `{service}`: host `{host_id}` \
                     has no {explicit} address"
                )));
            }
        }
        None => {
            if !host_has_address(host, keys::LAN_KEY) && !host_has_address(host, keys::MESH_KEY) {
                return Err(fail(format!(
                    "{prefix}.host: probe `{service}`: host `{host_id}` has no \
                     lan or mesh address"
                )));
            }
        }
    }
    Ok(())
}

/// Returns the scheme and path values of a probe for its module.
fn build_probe_scheme_path(
    module: &str,
    port: &Value,
    probe: &Map<String, Value>,
    prefix: &str,
    service: &str,
) -> Result<(Value, Value), ConfigError> {
    if module != keys::MODULE_TCP_CONNECT {
        return Ok((
            probe
                .get(keys::SCHEME_KEY)
                .cloned()
                .unwrap_or_else(|| Value::String(keys::DEFAULT_TARGET_SCHEME.to_string())),
            probe
                .get(keys::PATH_KEY)
                .cloned()
                .unwrap_or_else(|| Value::String(keys::DEFAULT_PROBE_PATH.to_string())),
        ));
    }
    if port.is_null() {
        return Err(fail(format!(
            "{prefix}.port: probe `{service}` tcp_connect requires a port"
        )));
    }
    Ok((Value::Null, Value::Null))
}

/// Writes the resolved fields back into one probe document.
fn finish_probe(
    probe: &mut Map<String, Value>,
    host_id: String,
    port: Value,
    scheme_path: (Value, Value),
    explicit_address: Option<String>,
    module: String,
    route_key: Option<String>,
) {
    let (scheme_value, path_value) = scheme_path;
    probe.insert(keys::HOST_KEY.to_string(), Value::String(host_id));
    probe.insert(keys::PORT_KEY.to_string(), port);
    probe.insert(keys::SCHEME_KEY.to_string(), scheme_value);
    probe.insert(keys::PATH_KEY.to_string(), path_value);
    probe.insert(
        keys::ADDRESS_KEY.to_string(),
        explicit_address.map(Value::String).unwrap_or(Value::Null),
    );
    probe.insert(keys::MODULE_KEY.to_string(), Value::String(module));
    probe.insert(keys::INTERNAL_TARGET_KEY.to_string(), Value::Null);
    probe.insert(
        keys::ROUTE_KEY.to_string(),
        route_key.map(Value::String).unwrap_or(Value::Null),
    );
}

/// Parses one `probes.yaml` entry into its normalized document.
fn parse_probe(
    raw: &Value,
    index: usize,
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    lookup: &BTreeMap<String, Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<Value, ConfigError> {
    let prefix = format!("{}: $.probes[{index}]", path.display());
    let mut probe = get_object(raw, &prefix)?.clone();
    let service = get_string_field(&probe, keys::SERVICE_KEY, &prefix)?;
    if let Some(internal) = parse_internal_target_probe(&probe) {
        return Ok(internal);
    }
    let route_key = get_optional_string_field(&probe, keys::ROUTE_KEY);
    let (host_id, port, module) = match &route_key {
        Some(route_key_text) => resolve_route_probe_target(
            &probe,
            route_key_text,
            &prefix,
            &service,
            lookup,
            workloads,
        )?,
        None => {
            let host_id = get_string_field(&probe, keys::HOST_KEY, &prefix)?;
            let port = probe.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null);
            let module = get_string_field(&probe, keys::MODULE_KEY, &prefix)?;
            (host_id, port, module)
        }
    };
    let Some(host) = hosts_by_id.get(&host_id) else {
        return Err(fail(format!(
            "{prefix}.host: probe `{service}` references unknown host `{host_id}`"
        )));
    };
    let explicit_address = get_optional_string_field(&probe, keys::ADDRESS_KEY);
    validate_probe_address(host, &explicit_address, &prefix, &service, &host_id)?;
    let (scheme_value, path_value) =
        build_probe_scheme_path(&module, &port, &probe, &prefix, &service)?;
    finish_probe(
        &mut probe,
        host_id,
        port,
        (scheme_value, path_value),
        explicit_address,
        module,
        route_key,
    );
    Ok(Value::Object(probe))
}

/// Rejects probes that resolve to the same local target twice.
fn validate_unique_probes(
    probes: &[Value],
    hosts_by_id: &BTreeMap<String, Value>,
    path: &Path,
) -> Result<(), ConfigError> {
    let mut seen_probes: HashSet<(String, String, String)> = HashSet::new();
    for probe in probes {
        let host = probe
            .get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .and_then(|host_id| hosts_by_id.get(host_id));
        let target = local_probe_target(host, probe)?;
        let key = (
            target.clone(),
            probe
                .get(keys::MODULE_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            probe
                .get(keys::SERVICE_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        );
        if !seen_probes.insert(key) {
            return Err(fail(format!(
                "{}: duplicate probe `{}` for `{target}`",
                path.display(),
                probe
                    .get(keys::SERVICE_KEY)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            )));
        }
    }
    Ok(())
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
        probes.push(parse_probe(
            raw,
            index,
            &path,
            hosts_by_id,
            &lookup,
            workloads,
        )?);
    }
    validate_unique_probes(&probes, hosts_by_id, &path)?;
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

/// Returns the native service documents of an agent host document.
fn get_native_services(otti: &Value) -> &[Value] {
    otti.get(keys::NATIVE_SERVICES_KEY)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Returns the otti document of a host when the host is an agent host.
fn get_agent_otti(host: &Value) -> Option<&Value> {
    let otti = host.get(keys::OTTI_KEY).filter(|value| !value.is_null())?;
    match otti.get(keys::KIND_KEY).and_then(Value::as_str) {
        Some(keys::OTTI_AGENT_KIND) => Some(otti),
        _ => None,
    }
}

/// Rejects role references to unknown hosts.
fn validate_role_host_references(
    roles: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    for (role, host_id) in roles {
        let host_text = host_id.as_str().unwrap_or_default();
        if !hosts_by_id.contains_key(host_text) {
            return Err(fail(format!(
                "instance.roles.{role} references unknown host `{host_text}`"
            )));
        }
    }
    Ok(())
}

/// Rejects a host parent that is unknown or forms a cycle.
fn validate_host_parent(
    host_id: &str,
    parent_id: &str,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    if !hosts_by_id.contains_key(parent_id) {
        return Err(fail(format!(
            "host `{host_id}` parent references unknown host `{parent_id}`"
        )));
    }
    let mut seen: HashSet<String> = HashSet::from([host_id.to_string()]);
    let mut current = Some(parent_id.to_string());
    while let Some(current_id) = current {
        if !seen.insert(current_id.clone()) {
            return Err(fail(format!("host `{host_id}` parent cycle")));
        }
        current = hosts_by_id
            .get(&current_id)
            .and_then(|value| value.get(keys::PARENT_KEY))
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    Ok(())
}

/// Rejects an agent whose otti server has no address for the chosen key.
fn validate_otti_server_address(
    otti: &Value,
    roles: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    let server_host_id = roles
        .get(keys::ROLE_OTTI_SERVER)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let server_host = &hosts_by_id[server_host_id];
    let server_key = otti
        .get(keys::SERVER_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !host_has_address(server_host, &server_key) {
        return Err(fail(format!(
            "role `otti_server` host `{server_host_id}` has no {server_key} address"
        )));
    }
    Ok(())
}

/// Validates the label service references of one agent host document.
fn validate_host_labels(
    otti: &Value,
    host_id: &str,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    if let Some(labels) = otti.get(keys::LABELS_KEY).and_then(Value::as_object) {
        validate_label_service_references(labels, &format!("host `{host_id}`"), hosts_by_id)?;
    }
    for service in get_native_services(otti) {
        if let Some(labels) = service.get(keys::LABELS_KEY).and_then(Value::as_object) {
            let service_name = service
                .get(keys::NAME_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default();
            validate_label_service_references(
                labels,
                &format!("host `{host_id}` native service `{service_name}`"),
                hosts_by_id,
            )?;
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
    validate_role_host_references(roles, hosts_by_id)?;
    for host in hosts {
        let host_id = host
            .get(keys::ID_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if let Some(parent_id) = host
            .get(keys::PARENT_KEY)
            .and_then(Value::as_str)
            .map(str::to_string)
            .as_deref()
        {
            validate_host_parent(&host_id, parent_id, hosts_by_id)?;
        }
        if let Some(otti) = get_agent_otti(host) {
            validate_otti_server_address(otti, roles, hosts_by_id)?;
        }
    }
    for host in hosts {
        if let Some(otti) = get_agent_otti(host) {
            let host_id = host
                .get(keys::ID_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default();
            validate_host_labels(otti, host_id, hosts_by_id)?;
        }
    }
    Ok(())
}

/// Rejects routes when the ingress roles or their mesh addresses are missing.
fn validate_ingress_role_addresses(
    instance_object: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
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
    if !host_has_address(&hosts_by_id[routing_id.as_str()], keys::MESH_KEY) {
        return Err(fail(format!(
            "role `ingress_routing` host `{routing_id}` has no mesh address"
        )));
    }
    if !host_has_address(&hosts_by_id[edge_id.as_str()], keys::MESH_KEY) {
        return Err(fail(format!(
            "role `ingress_edge` host `{edge_id}` has no mesh address"
        )));
    }
    Ok(())
}

/// Rejects native services whose route is unknown or not native access.
fn validate_native_service_routes(
    otti: &Value,
    host_id: &str,
    route_by_name: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    for service in get_native_services(otti) {
        let Some(route_name) = service.get(keys::ROUTE_KEY).and_then(Value::as_str) else {
            continue;
        };
        let service_name = service
            .get(keys::NAME_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(route) = route_by_name.get(route_name) else {
            return Err(fail(format!(
                "host `{host_id}` native service `{service_name}` \
                 route references unknown route `{route_name}`"
            )));
        };
        if route.get(keys::ACCESS_KEY).and_then(Value::as_str) != Some(keys::ACCESS_NATIVE) {
            return Err(fail(format!(
                "host `{host_id}` native service `{service_name}` \
                 route `{route_name}` must have native access"
            )));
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
        validate_ingress_role_addresses(instance_object, hosts_by_id)?;
        route_by_name = get_routes_by_name(get_route_documents(routes_value));
    }
    for host in hosts_by_id.values() {
        if let Some(otti) = get_agent_otti(host) {
            let host_id = host
                .get(keys::ID_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default();
            validate_native_service_routes(otti, host_id, &route_by_name)?;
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
