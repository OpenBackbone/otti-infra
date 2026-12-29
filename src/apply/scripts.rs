//! Remote shell script builders for apply and diff runs.

use super::{
    get_service_value, get_service_value_text, get_valid_absolute_path, is_valid_data_mode,
};
use crate::bundle::Bundle;
use crate::constant as keys;
use crate::error::ApplyError;
use crate::otti_client::{convert_json_value_to_text, is_json_value_truthy};
use crate::render::format::join_lines;
use crate::ssh_transport::{RemoteTransport, build_remote_preamble, quote_shell_value};
use crate::text::build_templated_text;
use serde_json::Value;

/// Returns the remote shell preamble for a transport's current sudo setting.
fn get_full_preamble(transport: &dyn RemoteTransport) -> String {
    build_remote_preamble(transport.get_force_sudo())
}

/// Returns the remote shell preamble without its trailing newline.
fn get_trimmed_preamble(transport: &dyn RemoteTransport) -> String {
    get_full_preamble(transport)
        .trim_end_matches(keys::LINE_ENDING)
        .to_string()
}

/// Returns the shell-quoted parts of a command joined by spaces.
fn quote_command_parts(parts: &[String]) -> String {
    parts
        .iter()
        .map(|part| quote_shell_value(part))
        .collect::<Vec<String>>()
        .join(keys::DIFF_LINE_PREFIX_SPACE)
}

/// Renders one script template with shared preamble and directory values.
fn build_script(
    template: &str,
    preamble: &str,
    directory: &str,
    extra_values: &[(&str, &str)],
) -> String {
    let quoted_directory = quote_shell_value(directory);
    let mut values: Vec<(&str, &str)> = vec![
        (keys::PREAMBLE_PLACEHOLDER, preamble),
        (keys::DIRECTORY_PLACEHOLDER, &quoted_directory),
    ];
    values.extend_from_slice(extra_values);
    build_templated_text(template, &values)
}

/// Builds a remote script running one docker compose command in directory.
pub(super) fn build_compose_script(
    transport: &dyn RemoteTransport,
    directory: &str,
    compose_args: &[String],
    command_parts: &[String],
) -> String {
    let preamble = get_full_preamble(transport);
    let compose_args_text = quote_command_parts(compose_args);
    let command_text = quote_command_parts(command_parts);
    build_script(
        keys::COMPOSE_SCRIPT_TEMPLATE,
        &preamble,
        directory,
        &[
            (keys::ARGS_PLACEHOLDER, &compose_args_text),
            (keys::COMMAND_PLACEHOLDER, &command_text),
        ],
    )
}

/// Builds the remote script creating data directories from service.yaml.
pub(super) fn build_data_directory_script(
    transport: &dyn RemoteTransport,
    data_entries: &[Value],
) -> Result<String, ApplyError> {
    let mut lines: Vec<String> = vec![get_full_preamble(transport)];
    for entry in data_entries {
        if !entry.is_object() {
            return Err(ApplyError::new(keys::SERVICE_DATA_ENTRIES_MESSAGE));
        }
        let raw_path = entry.get(keys::PATH_KEY);
        let path = match get_valid_absolute_path(raw_path) {
            Some(path) => path,
            None => {
                return Err(ApplyError::new(build_templated_text(
                    keys::SERVICE_DATA_PATH_MESSAGE,
                    &[(keys::PATH_PLACEHOLDER, &get_service_value_text(raw_path))],
                )));
            }
        };
        let mode_value = entry.get(keys::MODE_KEY);
        let mode = match mode_value {
            Some(value) => convert_json_value_to_text(value),
            None => keys::DEFAULT_DATA_MODE.to_string(),
        };
        if !is_valid_data_mode(&mode) {
            return Err(ApplyError::new(build_templated_text(
                keys::SERVICE_DATA_MODE_MESSAGE,
                &[
                    (keys::MODE_PLACEHOLDER, &mode),
                    (keys::PATH_PLACEHOLDER, &path),
                ],
            )));
        }
        let quoted_path = quote_shell_value(&path);
        lines.push(build_templated_text(
            keys::DATA_MKDIR_TEMPLATE,
            &[(keys::PATH_PLACEHOLDER, &quoted_path)],
        ));
        lines.push(build_templated_text(
            keys::DATA_CHMOD_TEMPLATE,
            &[
                (keys::MODE_PLACEHOLDER, &quote_shell_value(&mode)),
                (keys::PATH_PLACEHOLDER, &quoted_path),
            ],
        ));
        if let Some(owner) = entry.get(keys::OWNER_KEY)
            && !owner.is_null()
        {
            lines.push(build_templated_text(
                keys::DATA_CHOWN_TEMPLATE,
                &[
                    (
                        keys::OWNER_PLACEHOLDER,
                        &quote_shell_value(&convert_json_value_to_text(owner)),
                    ),
                    (keys::PATH_PLACEHOLDER, &quoted_path),
                ],
            ));
        }
    }
    Ok(join_lines(&lines))
}

/// Builds a remote script executing one bundle hook as the deploy user.
pub(super) fn build_hook_script(
    transport: &dyn RemoteTransport,
    directory: &str,
    hook: &str,
) -> String {
    let preamble = get_trimmed_preamble(transport);
    let quoted_hook = quote_shell_value(hook);
    build_script(
        keys::HOOK_SCRIPT_TEMPLATE,
        &preamble,
        directory,
        &[(keys::HOOK_PLACEHOLDER, &quoted_hook)],
    )
}

/// Syncs staged Traefik dynamic files into the live bind-mounted directory.
pub(super) fn build_traefik_dynamic_script(
    transport: &dyn RemoteTransport,
    directory: &str,
) -> String {
    let preamble = get_trimmed_preamble(transport);
    let dynamic_directory = quote_shell_value(keys::TRAEFIK_DYNAMIC_DIRECTORY);
    build_script(
        keys::TRAEFIK_DYNAMIC_SCRIPT_TEMPLATE,
        &preamble,
        directory,
        &[(keys::TARGET_PLACEHOLDER, &dynamic_directory)],
    )
}

/// Builds the remote script rendering the Authelia configuration.
pub(super) fn build_authelia_config_script(
    transport: &dyn RemoteTransport,
    directory: &str,
) -> String {
    let config_path = format!(
        "{}{}{}",
        keys::AUTHELIA_STATE_DIRECTORY,
        keys::PATH_SEPARATOR,
        keys::AUTHELIA_BUNDLE_CONFIG_FILENAME
    );
    let preamble = get_full_preamble(transport);
    let config_path_text = quote_shell_value(&config_path);
    let state_directory_text = quote_shell_value(keys::AUTHELIA_STATE_DIRECTORY);
    let changed_marker_text = quote_shell_value(keys::AUTHELIA_CHANGED_MARKER);
    let unchanged_marker_text = quote_shell_value(keys::AUTHELIA_UNCHANGED_MARKER);
    build_script(
        keys::AUTHELIA_CONFIG_SCRIPT_TEMPLATE,
        &preamble,
        directory,
        &[
            (keys::CONFIG_PATH_PLACEHOLDER, &config_path_text),
            (keys::STATE_DIRECTORY_PLACEHOLDER, &state_directory_text),
            (keys::OWNER_PLACEHOLDER, keys::AUTHELIA_OWNER),
            (keys::CHANGED_MARKER_PLACEHOLDER, &changed_marker_text),
            (keys::UNCHANGED_MARKER_PLACEHOLDER, &unchanged_marker_text),
        ],
    )
}

/// Renders one Caddyfile install or reload script.
fn build_caddyfile_script(
    transport: &dyn RemoteTransport,
    directory: &str,
    template: &str,
    inner: &str,
) -> String {
    let preamble = get_trimmed_preamble(transport);
    let etc_directory = quote_shell_value(keys::CADDY_ETC_DIRECTORY);
    let lock_path = quote_shell_value(&get_caddy_lock_path());
    build_script(
        template,
        &preamble,
        directory,
        &[
            (keys::ETC_PLACEHOLDER, &etc_directory),
            (keys::LOCK_PLACEHOLDER, &lock_path),
            (keys::INNER_PLACEHOLDER, inner),
        ],
    )
}

/// Builds the remote script validating and installing a staged Caddyfile.
pub(super) fn build_caddyfile_install_script(
    transport: &dyn RemoteTransport,
    directory: &str,
) -> String {
    build_caddyfile_script(
        transport,
        directory,
        keys::CADDYFILE_INSTALL_SCRIPT_TEMPLATE,
        keys::CADDYFILE_INSTALL_INNER_SCRIPT,
    )
}

/// Builds the remote script validating, reloading and replacing the Caddyfile.
pub(super) fn build_caddyfile_reload_script(
    transport: &dyn RemoteTransport,
    directory: &str,
) -> String {
    build_caddyfile_script(
        transport,
        directory,
        keys::CADDYFILE_RELOAD_SCRIPT_TEMPLATE,
        keys::CADDYFILE_RELOAD_INNER_SCRIPT,
    )
}

/// Returns the lock path serializing Caddyfile installs on hosts.
fn get_caddy_lock_path() -> String {
    format!(
        "{}{}{}",
        keys::CADDY_ETC_DIRECTORY,
        keys::PATH_SEPARATOR,
        keys::CADDY_LOCK_FILENAME
    )
}

/// Builds a remote script checking service.yaml required host paths.
pub(super) fn build_required_paths_script(
    transport: &dyn RemoteTransport,
    bundle: &Bundle,
) -> Result<Option<String>, ApplyError> {
    let require = match get_service_value(bundle, keys::SERVICE_REQUIRE_KEY) {
        Some(value) => value,
        None => {
            return Ok(None);
        }
    };
    let require_map = match require {
        Value::Object(_) => require,
        Value::Null => {
            return Ok(None);
        }
        _ => {
            return Err(ApplyError::new(build_templated_text(
                keys::SERVICE_REQUIRE_MESSAGE,
                &[(keys::TARGET_PLACEHOLDER, &bundle.target.name)],
            )));
        }
    };
    let paths_value = require_map.get(keys::SERVICE_PATHS_KEY);
    let paths = match paths_value {
        None => Vec::new(),
        Some(value) if !is_json_value_truthy(value) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(_) => {
            return Err(ApplyError::new(build_templated_text(
                keys::SERVICE_REQUIRE_PATHS_MESSAGE,
                &[(keys::TARGET_PLACEHOLDER, &bundle.target.name)],
            )));
        }
    };
    if paths.is_empty() {
        return Ok(None);
    }
    let mut lines: Vec<String> = vec![get_full_preamble(transport)];
    for path_value in &paths {
        let path = match get_valid_absolute_path(Some(path_value)) {
            Some(path) => path,
            None => {
                return Err(ApplyError::new(build_templated_text(
                    keys::SERVICE_REQUIRED_PATH_MESSAGE,
                    &[(
                        keys::PATH_PLACEHOLDER,
                        &convert_json_value_to_text(path_value),
                    )],
                )));
            }
        };
        let missing = build_templated_text(
            keys::REQUIRED_PATH_MISSING_TEMPLATE,
            &[(keys::PATH_PLACEHOLDER, &path)],
        );
        lines.push(build_templated_text(
            keys::REQUIRED_PATH_BLOCK_TEMPLATE,
            &[
                (keys::PATH_PLACEHOLDER, &quote_shell_value(&path)),
                (
                    keys::JSON_ERROR_MESSAGE_PLACEHOLDER,
                    &quote_shell_value(&missing),
                ),
            ],
        ));
    }
    Ok(Some(join_lines(&lines)))
}
