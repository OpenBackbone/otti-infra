use crate::config::Config;
use crate::constant as keys;
use crate::error::ConfigError;
use crate::render::format::yaml_document_text;
use crate::render::output::RenderedOutputs;
use crate::render::routes::{address_value, build_route_by_name, build_route_labels};
use crate::render::value::{
    build_format_document, get_field_value, get_object_clone_field, get_object_field,
    get_optional_string_field_value, get_role_host, get_string_field, insert_optional_value,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Builds one agent config's top-level self-node io.otti labels.
pub fn build_agent_labels(otti: &Value) -> Value {
    match otti.get(keys::LABELS_KEY) {
        Some(labels @ Value::Object(_)) => labels.clone(),
        _ => Value::Object(Map::new()),
    }
}

/// Builds one host's Otti agent YAML document.
pub fn build_otti_agent_document(config: &Config, host: &Value) -> Result<Value, ConfigError> {
    let otti = get_object_field(host, keys::OTTI_KEY)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let otti_value = Value::Object(otti.clone());
    let server_host = get_role_host(config, keys::ROLE_OTTI_SERVER).clone();
    let server_address = address_value(
        &server_host,
        &get_string_field(&otti_value, keys::SERVER_KEY),
    );
    let mut document = build_format_document();
    document.insert(
        keys::SERVER_URL_KEY.to_string(),
        Value::String(format!(
            "http://{server_address}:{}",
            keys::OTTI_SERVER_PORT
        )),
    );
    document.insert(
        keys::NAME_KEY.to_string(),
        Value::String(get_string_field(host, keys::ID_KEY)),
    );
    document.insert(
        keys::KIND_KEY.to_string(),
        Value::String(get_string_field(host, keys::KIND_KEY)),
    );
    document.insert(
        keys::STATE_DIR_KEY.to_string(),
        Value::String(keys::OTTI_STATE_DIR.to_string()),
    );
    document.insert(
        keys::METADATA_KEY.to_string(),
        build_agent_metadata(host, &otti_value),
    );
    insert_agent_labels(&otti_value, &mut document);
    document.insert(
        keys::COLLECTORS_KEY.to_string(),
        get_field_value(&otti_value, keys::COLLECTORS_KEY),
    );
    append_native_services(config, &otti_value, &mut document);
    Ok(Value::Object(document))
}

/// Builds the metadata mapping of one Otti agent document.
fn build_agent_metadata(host: &Value, otti: &Value) -> Value {
    let mut metadata = Map::new();
    metadata.insert(
        keys::DESIGNATION_KEY.to_string(),
        Value::String(get_string_field(otti, keys::DESIGNATION_KEY)),
    );
    metadata.insert(
        keys::ACCESS_SCOPE_KEY.to_string(),
        Value::String(get_string_field(otti, keys::ACCESS_SCOPE_KEY)),
    );
    if let Some(grafana) = get_optional_string_field_value(otti, keys::GRAFANA_KEY) {
        metadata.insert(keys::GRAFANA_KEY.to_string(), Value::String(grafana));
    }
    if let Some(addresses) = get_object_field(host, keys::ADDRESSES_KEY).and_then(Value::as_object)
    {
        for key in [keys::PUBLIC_KEY, keys::LAN_KEY, keys::MESH_KEY] {
            if let Some(address) = addresses.get(key) {
                metadata.insert(key.to_string(), address.clone());
            }
        }
    }
    Value::Object(metadata)
}

/// Inserts the top-level labels of one agent document, when non-empty.
fn insert_agent_labels(otti: &Value, document: &mut Map<String, Value>) {
    let labels = build_agent_labels(otti);
    if !labels.as_object().is_none_or(Map::is_empty) {
        document.insert(keys::LABELS_KEY.to_string(), labels);
    }
}

/// Appends the native services of one agent document, when configured.
fn append_native_services(config: &Config, otti: &Value, document: &mut Map<String, Value>) {
    let services = match otti
        .get(keys::NATIVE_SERVICES_KEY)
        .and_then(Value::as_array)
    {
        Some(services) if !services.is_empty() => services.clone(),
        _ => return,
    };
    let route_by_name = build_route_by_name(config);
    let native_services: Vec<Value> = services
        .iter()
        .map(|service| build_native_service(config, &route_by_name, service))
        .collect();
    document.insert(
        keys::NATIVE_SERVICES_KEY.to_string(),
        Value::Array(native_services),
    );
}

/// Builds one native-service entry of an agent document.
fn build_native_service(
    config: &Config,
    route_by_name: &BTreeMap<String, Value>,
    service: &Value,
) -> Value {
    let mut labels = get_object_clone_field(service, keys::LABELS_KEY);
    if let Some(route_name) = get_optional_string_field_value(service, keys::ROUTE_KEY)
        && let Some(route) = route_by_name.get(&route_name)
    {
        append_native_route_labels(config, route, &mut labels);
    }
    let mut native_service = Map::new();
    native_service.insert(
        keys::NAME_KEY.to_string(),
        Value::String(get_string_field(service, keys::NAME_KEY)),
    );
    if !labels.is_empty() {
        native_service.insert(keys::LABELS_KEY.to_string(), Value::Object(labels));
    }
    native_service.insert(
        keys::METADATA_KEY.to_string(),
        get_object_clone_field(service, keys::METADATA_KEY).into(),
    );
    Value::Object(native_service)
}

/// Appends the route labels of one native service.
fn append_native_route_labels(config: &Config, route: &Value, labels: &mut Map<String, Value>) {
    let alias = get_string_field(route, keys::NAME_KEY);
    let note = format!(
        "{}{}",
        keys::ROUTE_NOTE_PREFIX,
        get_string_field(route, keys::NATIVE_REASON_KEY)
    );
    labels.extend(build_route_labels(config, route, &alias, note));
}

/// Builds one inventory device transport, including ping and tcp fields.
pub fn build_inventory_transport(transport: &Value) -> Value {
    let mut inventory_transport = Map::new();
    for key in keys::INVENTORY_TRANSPORT_FIELD_KEYS {
        if let Some(value) = transport.get(key) {
            inventory_transport.insert(key.to_string(), value.clone());
        }
    }
    Value::Object(inventory_transport)
}

/// Builds one inventory device entry, including optional mac_address.
pub fn build_inventory_device(host: &Value, otti: &Value) -> Value {
    let mut device = Map::new();
    device.insert(
        keys::NAME_KEY.to_string(),
        Value::String(get_string_field(host, keys::ID_KEY)),
    );
    device.insert(
        keys::KIND_KEY.to_string(),
        Value::String(get_string_field(host, keys::KIND_KEY)),
    );
    device.insert(
        keys::METADATA_KEY.to_string(),
        Value::Object(get_object_clone_field(otti, keys::METADATA_KEY)),
    );
    insert_optional_value(otti, &mut device, keys::TTL_SECONDS_KEY);
    insert_optional_value(otti, &mut device, keys::MAC_ADDRESS_KEY);
    device.insert(
        keys::TRANSPORT_KEY.to_string(),
        build_inventory_transport(&get_field_value(otti, keys::TRANSPORT_KEY)),
    );
    Value::Object(device)
}

/// Builds the agentless proxy device inventory document.
pub fn build_inventory_document(config: &Config) -> Result<Value, ConfigError> {
    let devices: Vec<Value> = config
        .hosts
        .iter()
        .filter(|host| {
            get_object_field(host, keys::OTTI_KEY).is_some_and(|otti| {
                !otti.is_null()
                    && get_string_field(otti, keys::KIND_KEY) == keys::OTTI_INVENTORY_KIND
            })
        })
        .map(|host| build_inventory_device(host, &get_field_value(host, keys::OTTI_KEY)))
        .collect();
    let mut document = build_format_document();
    document.insert(keys::DEVICES_KEY.to_string(), Value::Array(devices));
    Ok(Value::Object(document))
}

/// Renders every Otti agent host config and the inventory.
pub fn render_otti_agent_outputs(config: &Config) -> Result<RenderedOutputs, ConfigError> {
    let mut outputs = RenderedOutputs::new();
    for host in &config.hosts {
        let otti = get_field_value(host, keys::OTTI_KEY);
        if otti.is_null() || get_string_field(&otti, keys::KIND_KEY) != keys::OTTI_AGENT_KIND {
            continue;
        }
        let relative_path = format!(
            "{}/{}.yaml",
            keys::OUTPUT_OTTI_HOST_DIRECTORY,
            get_string_field(host, keys::ID_KEY)
        );
        outputs.insert(
            relative_path,
            yaml_document_text(&build_otti_agent_document(config, host)?)?,
        );
    }
    outputs.insert(
        keys::OUTPUT_OTTI_INVENTORY.to_string(),
        yaml_document_text(&build_inventory_document(config)?)?,
    );
    Ok(outputs)
}
