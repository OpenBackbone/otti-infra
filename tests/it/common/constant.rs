//! Fixture locations shared by the integration tests.

use otti_infra::constant as keys;
use std::path::{Path, PathBuf};

/// Name of the synthetic example config fixture directory.
pub const EXAMPLE_CONFIG_NAME: &str = "config.example";
/// Name of the minimal config fixture directory.
pub const MINIMAL_CONFIG_NAME: &str = "minimal_config";
/// Directory holding per-test config overrides, keyed by variant name.
pub const VARIANTS_DIRECTORY_NAME: &str = "variants";
/// Name of the Otti client case fixture directory.
pub const OTTI_CLIENT_CASES_NAME: &str = "otti_client_cases";

/// Returns one fixture directory under `tests/data/`.
pub fn fixture_directory(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(name)
}

/// Returns the directory holding the named variant's override files.
pub fn variant_directory(name: &str) -> PathBuf {
    fixture_directory(VARIANTS_DIRECTORY_NAME).join(name)
}

/// File name of the example config's `demo` workload document.
pub const DEMO_WORKLOAD_FILE: &str = "demo.yaml";
/// Variant referencing a workload host that does not exist.
pub const UNKNOWN_WORKLOAD_HOST_VARIANT: &str = "unknown-workload-host";
/// Variant tagging a workload image with the unpinned `latest` tag.
pub const LATEST_IMAGE_TAG_VARIANT: &str = "latest-image-tag";
/// Variant duplicating a host id.
pub const DUPLICATE_HOST_ID_VARIANT: &str = "duplicate-host-id";
/// Variant with an invalid IPv4 `lan` address.
pub const INVALID_IPV4_LAN_VARIANT: &str = "invalid-ipv4-lan";
/// Variant removing the `id` from the first host.
pub const MISSING_HOST_ID_VARIANT: &str = "missing-host-id";
/// Variant with a double quote inside an invalid IPv4 value.
pub const INVALID_IPV4_DOUBLE_QUOTE_VARIANT: &str = "invalid-ipv4-double-quote";
/// Variant with a single quote inside an invalid IPv4 value.
pub const INVALID_IPV4_SINGLE_QUOTE_VARIANT: &str = "invalid-ipv4-single-quote";
/// Variant setting the instance format to a float.
pub const FLOAT_FORMAT_VARIANT: &str = "float-format";
/// Variant setting the instance format to a boolean.
pub const BOOLEAN_FORMAT_VARIANT: &str = "boolean-format";
/// Variant duplicating the instance format key.
pub const DUPLICATE_KEY_VARIANT: &str = "duplicate-key";
/// Variant writing the instance lan network as a dotted netmask.
pub const NETMASK_LAN_VARIANT: &str = "netmask-lan";
/// Variant writing the instance lan network as a bare address.
pub const BARE_LAN_VARIANT: &str = "bare-lan";
/// Variant writing the instance lan prefix with a plus sign.
pub const SIGNED_PREFIX_VARIANT: &str = "signed-prefix";
/// Variant adding a directory named like a workload file.
pub const WORKLOAD_DIRECTORY_VARIANT: &str = "workload-directory";
/// Variant writing the instance lan network as a dotted hostmask.
pub const HOSTMASK_LAN_VARIANT: &str = "hostmask-lan";
/// Variant duplicating the instance zone key, not its first key.
pub const DUPLICATE_ZONE_KEY_VARIANT: &str = "duplicate-zone-key";
/// Variant setting the worker-agent reason to an array.
pub const INVALID_REASON_ARRAY_VARIANT: &str = "invalid-reason-array";
/// Variant setting the worker-agent reason to an object.
pub const INVALID_REASON_OBJECT_VARIANT: &str = "invalid-reason-object";
/// Variant corrupting the hosts document with invalid UTF-8.
pub const INVALID_UTF8_VARIANT: &str = "invalid-utf8";
/// File name of the workload-directory variant's directory entry.
pub const BAD_WORKLOAD_FILE: &str = "bad.yaml";
/// File name of the example config's `worker-agent` workload document.
pub const WORKER_AGENT_FILE: &str = "worker-agent.yaml";
/// Variant setting the worker-agent reason to a quoted-`true` array.
pub const INVALID_REASON_QUOTED_TRUE_VARIANT: &str = "invalid-reason-quoted-true";
/// Variant duplicating the first host `id` key after its sequence marker.
pub const DUPLICATE_HOST_ID_KEY_VARIANT: &str = "duplicate-host-id-key";
/// Variant duplicating the first host `id` key after a wide `-   ` marker.
pub const DUPLICATE_HOST_ID_KEY_SPACED_VARIANT: &str = "duplicate-host-id-key-spaced";
/// Variant ending the hosts document inside a two-byte UTF-8 sequence.
pub const INVALID_UTF8_INCOMPLETE_VARIANT: &str = "invalid-utf8-incomplete";
/// Variant breaking a three-byte UTF-8 sequence with an ASCII byte.
pub const INVALID_UTF8_CONTINUATION_VARIANT: &str = "invalid-utf8-continuation";
/// Variant marking the manual workload as scaffold.
pub const SCAFFOLD_WORKLOAD_VARIANT: &str = "scaffold-workload";
/// Variant placing the demo workload on the non-routing worker host.
pub const DEMO_ON_WORKER_VARIANT: &str = "demo-on-worker";
/// Variant making the workloads directory itself a blueprint overlay.
pub const WORKLOADS_OVERLAY_VARIANT: &str = "workloads-overlay";
/// Route entry fixture adding a route with a workload block.
pub const WORKLOAD_ROUTE_ENTRY_NAME: &str = "workload-route";
/// Route entry fixture adding a Traefik management route.
pub const MANAGEMENT_ROUTE_ENTRY_NAME: &str = "management-route";
/// Variant setting workload env template references.
pub const WORKLOAD_TEMPLATE_ENV_VARIANT: &str = "workload-template-env";
/// Directory holding route entry fragments appended to the example routes.
pub const ROUTE_ENTRIES_DIRECTORY_NAME: &str = "route_entries";
/// CLI argument naming the instance config directory.
pub const CONFIG_ARGUMENT: &str = "--config";
/// CLI argument naming workload projects to deploy.
pub const PROJECT_ARGUMENT: &str = "--project";
/// CLI argument naming the ingress group to deploy.
pub const INGRESS_ARGUMENT: &str = "--ingress";
/// CLI argument selecting every pipeline workload.
pub const ALL_WORKLOADS_ARGUMENT: &str = "--all-workloads";
/// CLI argument limiting the selection to one scope.
pub const SCOPE_ARGUMENT: &str = "--scope";
/// CLI argument allowing an explicitly named `manual` workload.
pub const INCLUDE_MANUAL_ARGUMENT: &str = "--include-manual";
/// CLI argument mapping one changed repository path to targets.
pub const CHANGED_FILE_ARGUMENT: &str = "--changed-file";
/// CLI argument reading changed repository paths from stdin.
pub const CHANGED_FILES_FROM_STDIN_ARGUMENT: &str = "--changed-files-from-stdin";
/// Relative config argument naming the parent directory's config directory.
pub const PARENT_CONFIG_ARGUMENT: &str = "../config";
/// Repository-relative changed path of the example config's `demo` workload.
pub const CHANGED_DEMO_PATH: &str = "config/workloads/demo.yaml";
/// Repository-relative changed path of the example demo blueprint compose.
pub const CHANGED_BLUEPRINT_DEMO_PATH: &str = "platform/blueprints/demo/compose.yaml";
/// Repository-relative changed path of the render emitters module.
pub const CHANGED_RENDER_EMITTERS_PATH: &str = "platform/render/render_emitters.py";
/// Repository-relative changed path of the Traefik ingress compose.
pub const CHANGED_TRAEFIK_PATH: &str = "platform/ingress/traefik/compose.yaml";
/// Repository-relative changed path of the Caddy ingress compose.
pub const CHANGED_CADDY_PATH: &str = "platform/ingress/caddy/compose.yaml";
/// Repository-relative changed path of the Authelia ingress compose.
pub const CHANGED_AUTHELIA_PATH: &str = "platform/ingress/authelia/compose.yaml";
/// Repository-relative changed path of a non-YAML file under a workload.
pub const CHANGED_WORKLOADS_README_PATH: &str = "config/workloads/demo/README.md";
/// Repository-relative changed path of a nested YAML file under a workload.
pub const CHANGED_WORKLOADS_COMPOSE_PATH: &str = "config/workloads/demo/compose.yaml";
/// Invalid ingress group or scope value used by rejection tests.
pub const INVALID_SELECTION_VALUE: &str = "typo";
/// Name of the example config's manual worker-agent workload.
pub const WORKER_AGENT_PROJECT: &str = "worker-agent";
/// Alias of the example config's control host.
pub const CONTROL_HOST_ALIAS: &str = "ctrl";
/// Name of the example config's demo project.
pub const DEMO_PROJECT: &str = "demo";
/// Relative path of the example config fixture from the crate root.
pub const EXAMPLE_CONFIG_RELATIVE_DIRECTORY: &str = "tests/data/config.example";
/// Schema message of the invalid-IPv4-lan variant's hosts document.
pub const INVALID_IPV4_LAN_MESSAGE: &str = "$.hosts[1].lan: '999.1.1.1' is not a 'ipv4'";
/// Schema message of the missing-host-id variant's hosts document.
pub const MISSING_HOST_ID_MESSAGE: &str = "$.hosts[0]: 'id' is a required property";
/// Zone of the synthetic example config.
pub const EXAMPLE_ZONE: &str = "example.com";
/// ID of the example config's worker host.
pub const WORKER_HOST_ID: &str = "worker-01";
/// Unknown parent ID assigned by the dangling-parent-host test.
pub const MISSING_PARENT_HOST_ID: &str = "missing-host";
/// Name of the example config's app route.
pub const APP_ROUTE_NAME: &str = "app";
/// Error text of the dangling-parent-host test.
pub const DANGLING_PARENT_HOST_ERROR: &str =
    "host `worker-01` parent references unknown host `missing-host`";
/// Error text of the missing-ingress-routing test.
pub const MISSING_INGRESS_ROUTING_ERROR: &str =
    "routes.yaml requires instance.roles.ingress_routing";
/// Invalid route hostname used by the invalid-route-hostname test.
pub const INVALID_ROUTE_HOSTNAME: &str = "app.other.test";
/// Separator between a document path and its error message.
pub const ERROR_MESSAGE_SEPARATOR: &str = ": ";
/// Name of the Python-rendered example outputs fixture directory.
pub const RENDERED_EXAMPLE_NAME: &str = "rendered.example";
/// Name of the management-route rendered outputs fixture directory.
pub const RENDERED_MANAGEMENT_ROUTE_NAME: &str = "rendered.management-route";
/// Name of the wildcard-cert rendered outputs fixture directory.
pub const RENDERED_WILDCARD_CERT_NAME: &str = "rendered.wildcard-cert";
/// Name of the workload-template-env rendered outputs fixture directory.
pub const RENDERED_WORKLOAD_TEMPLATE_ENV_NAME: &str = "rendered.workload-template-env";
/// Expected management-route Authelia rules fixture path.
pub const MANAGEMENT_AUTHELIA_RULES_PATH: &str = "ingress/authelia/management-rules.yaml";
/// Expected count of rendered ingress artifacts for the example config.
pub const EXAMPLE_INGRESS_ARTIFACT_COUNT: usize = 6;
/// Expected count of rendered ingress artifacts for a management-route config.
pub const MANAGEMENT_INGRESS_ARTIFACT_COUNT: usize = 8;
/// Rendered ingress artifacts that exist only for a management route.
pub const MANAGEMENT_INGRESS_ARTIFACT_PATHS: [&str; 2] = [
    keys::OUTPUT_TRAEFIK_DASHBOARD,
    keys::OUTPUT_TRAEFIK_COMPOSE_OVERRIDE,
];
/// File suffix of YAML documents using the short extension.
pub const YML_SUFFIX: &str = ".yml";
/// Name of the fake repository fixture directory.
pub const REPOSITORY_EXAMPLE_NAME: &str = "repository.example";
/// Env key used by the unknown-template-reference rejection test.
pub const TEMPLATE_TEST_ENV_KEY: &str = "TEMPLATE_TEST";
/// Malformed template reference used by the rejection test.
pub const UNKNOWN_TEMPLATE_REFERENCE: &str = "{bogus}";
/// Blueprint fixture whose env key is an unquoted integer.
pub const NUMERIC_ENV_KEY_BLUEPRINT: &str = "numeric-env-key";
/// Blueprint fixture whose env uses the flow form with an integer key.
pub const FLOW_NUMERIC_ENV_KEY_BLUEPRINT: &str = "flow-numeric-env-key";
/// Blueprint fixture whose env value is the plain boolean word `yes`.
pub const BOOLEAN_ENV_VALUE_BLUEPRINT: &str = "boolean-env-value";
/// Blueprint fixture whose env value quotes the word `yes`.
pub const QUOTED_ENV_VALUE_BLUEPRINT: &str = "quoted-env-value";
/// Env key of the boolean/quoted blueprint fixtures.
pub const SAMPLE_ENV_KEY: &str = "SAMPLE_KEY";
/// Blueprint fixture whose env value carries an explicit boolean tag.
pub const TAGGED_BOOLEAN_ENV_VALUE_BLUEPRINT: &str = "tagged-boolean-env-value";
/// Blueprint fixture whose env value carries an explicit integer tag.
pub const TAGGED_INTEGER_ENV_VALUE_BLUEPRINT: &str = "tagged-integer-env-value";
/// Blueprint fixture whose env value carries an explicit string tag.
pub const TAGGED_STRING_ENV_VALUE_BLUEPRINT: &str = "tagged-string-env-value";
/// Blueprint fixture whose env key carries an explicit integer tag.
pub const TAGGED_INTEGER_ENV_KEY_BLUEPRINT: &str = "tagged-integer-env-key";
/// Blueprint fixture whose env value carries an explicit binary tag.
pub const BINARY_ENV_VALUE_BLUEPRINT: &str = "binary-env-value";
/// Blueprint fixture whose env key carries an explicit binary tag.
pub const BINARY_ENV_KEY_BLUEPRINT: &str = "binary-env-key";
/// Blueprint fixture whose binary env value is missing its padding.
pub const MALFORMED_BINARY_ENV_VALUE_BLUEPRINT: &str = "malformed-binary-env-value";
/// Blueprint fixture whose binary env key pads before its data.
pub const MISPLACED_PADDING_ENV_KEY_BLUEPRINT: &str = "misplaced-padding-env-key";
/// Blueprint fixture whose binary env key pads inside its data.
pub const INNER_PADDING_ENV_KEY_BLUEPRINT: &str = "inner-padding-env-key";
/// Blueprint fixture whose binary env key decodes to quote bytes.
pub const QUOTE_BYTES_ENV_KEY_BLUEPRINT: &str = "quote-bytes-env-key";
/// Blueprint fixture whose binary env key pads before more data.
pub const PENDING_PAD_ENV_KEY_BLUEPRINT: &str = "pending-pad-env-key";
/// Blueprint fixture whose binary env key pads before two data characters.
pub const PENDING_PAD_MORE_ENV_KEY_BLUEPRINT: &str = "pending-pad-more-env-key";
/// Argument naming the rendered-artifacts output directory.
pub const OUT_ARGUMENT: &str = "--out";
/// Argument requesting validation without writing files.
pub const VALIDATE_ARGUMENT: &str = "--validate";
/// File name of the generated Python diff fixture cases.
pub const DIFF_CASES_NAME: &str = "diff_cases.json";
/// Name of the synthetic bundle fixture directory.
pub const BUNDLE_EXAMPLE_NAME: &str = "bundle.example";
/// Name of the directory holding Python-generated bundle tar cases.
pub const BUNDLE_TAR_CASES_NAME: &str = "bundle_tar_cases";
/// File extension of the Python-generated bundle tar cases.
pub const BUNDLE_TAR_EXTENSION: &str = ".tar";
/// Env text rendered for the manual-mode demo workload.
pub const DEMO_MANUAL_ENV_TEXT: &str = "DEMO_KEY=demo-value\nDEMO_MESSAGE=hello\nIMAGE=registry.example.test/lab/demo:sha-000000000001\n";
/// Name of the directory holding bundle service-document JSON cases.
pub const BUNDLE_SERVICE_CASES_NAME: &str = "bundle_service_cases";
/// File extension of one bundle service-document JSON case.
pub const BUNDLE_SERVICE_CASE_EXTENSION: &str = ".json";
/// Variant whose demo workload is manual mode.
pub const MANUAL_DEMO_VARIANT: &str = "manual-demo";
/// Variant adding the typed-manifest workload.
pub const TYPED_MANIFEST_WORKLOAD_VARIANT: &str = "typed-manifest-workload";
/// Project name of the typed-manifest bundle fixture workload.
pub const TYPED_MANIFEST_PROJECT: &str = "typed-manifest";
/// File extension of the plain-text tar case payloads.
pub const TEXT_FILE_EXTENSION: &str = ".txt";
/// File extension of one bundle tar case entry-name file.
pub const TAR_CASE_NAME_EXTENSION: &str = ".name";

/// Name of the directory holding SSH transport oracle cases.
pub const SSH_TRANSPORT_CASES_NAME: &str = "ssh_transport_cases";
/// Name of the SSH transport host document fixture directory.
pub const SSH_TRANSPORT_HOSTS_NAME: &str = "hosts";
/// Name of the SSH transport tar case fixture directory.
pub const SSH_TRANSPORT_TAR_CASES_NAME: &str = "tar_cases";
/// File extension of one SSH transport tar case fixture.
pub const SSH_TRANSPORT_TAR_CASE_EXTENSION: &str = ".tar";
/// File name of the plain remote preamble oracle script.
pub const SSH_TRANSPORT_PREAMBLE_PLAIN_FILE: &str = "preamble_plain.sh";
/// File name of the forced-sudo remote preamble oracle script.
pub const SSH_TRANSPORT_PREAMBLE_SUDO_FILE: &str = "preamble_sudo.sh";
/// File name of the bundle staging oracle script.
pub const SSH_TRANSPORT_STAGE_BUNDLE_SCRIPT_FILE: &str = "stage_bundle_script.sh";
/// File name of the read-current-files oracle script.
pub const SSH_TRANSPORT_READ_CURRENT_FILES_SCRIPT_FILE: &str = "read_current_files_script.sh";
/// File name of the read-remote-file oracle script.
pub const SSH_TRANSPORT_READ_REMOTE_FILE_SCRIPT_FILE: &str = "read_remote_file_script.sh";
/// File name of the write-remote-file oracle script.
pub const SSH_TRANSPORT_WRITE_REMOTE_FILE_SCRIPT_FILE: &str = "write_remote_file_script.sh";
/// File name of the remote files oracle tar archive.
pub const SSH_TRANSPORT_REMOTE_FILES_TAR_FILE: &str = "remote_files.tar";
/// Host document name of the deploy-config host fixture.
pub const HOST_FIXTURE_FILE: &str = "host.json";
/// Host document name of the ssh-only host fixture.
pub const HOST_SSH_ONLY_FIXTURE_FILE: &str = "host-ssh-only.json";
/// Host document name of the host without deploy or ssh config.
pub const HOST_NO_CONFIG_FIXTURE_FILE: &str = "host-no-config.json";
/// Host document name of the host with an unknown address key.
pub const HOST_MISSING_ADDRESS_FIXTURE_FILE: &str = "host-missing-address.json";
/// Host document name of the host without a deploy user.
pub const HOST_NO_USER_FIXTURE_FILE: &str = "host-no-user.json";
/// Name of the directory holding apply orchestration oracle cases.
pub const APPLY_CASES_NAME: &str = "apply_cases";
/// Host id of the fake apply transport targets.
pub const APPLY_HOST_ID: &str = "h1";
/// `--list-targets` argument of the apply command.
pub const LIST_TARGETS_ARGUMENT: &str = "--list-targets";
/// `--no-otti` argument of the apply command.
pub const NO_OTTI_ARGUMENT: &str = "--no-otti";
/// `--diff` argument of the apply command.
pub const DIFF_ARGUMENT: &str = "--diff";
/// `--dry-run` argument of the apply command.
pub const DRY_RUN_ARGUMENT: &str = "--dry-run";
/// File name of the healthy compose ps fixture of the apply cases.
pub const APPLY_PS_HEALTHY_FILE: &str = "compose_ps_healthy.json";
/// File name of the unhealthy compose ps fixture of the apply cases.
pub const APPLY_PS_UNHEALTHY_FILE: &str = "compose_ps_unhealthy.json";
/// File name of the not-running compose ps fixture of the apply cases.
pub const APPLY_PS_NOT_RUNNING_FILE: &str = "compose_ps_not_running.json";
/// File name of the empty compose ps fixture of the apply cases.
pub const APPLY_PS_EMPTY_FILE: &str = "compose_ps_empty.txt";
/// File name of the malformed compose ps fixture of the apply cases.
pub const APPLY_PS_MALFORMED_FILE: &str = "compose_ps_malformed.txt";
/// File name of the NDJSON compose ps fixture of the apply cases.
pub const APPLY_PS_NDJSON_FILE: &str = "compose_ps_ndjson.txt";
/// File name of the Otti open-change success fixture.
pub const OTTI_OPEN_ID_FILE: &str = "open_id.json";
/// File name of the Otti close-change success fixture.
pub const OTTI_CLOSE_OK_FILE: &str = "close_ok.json";
/// Bearer token of the scripted Otti server used by lifecycle tests.
pub const SCRIPTED_OTTI_TOKEN: &str = "secret-token";
/// Base URL of the scripted Otti server used by lifecycle tests.
pub const SCRIPTED_OTTI_SERVER_URL: &str = "http://otti.example:9000";
/// Fixture directory of the teardown script stub programs.
pub const TEARDOWN_STUBS_NAME: &str = "teardown_stubs";
/// Stub program name the teardown script invokes for privilege escalation.
pub const TEARDOWN_SUDO_STUB_NAME: &str = "sudo";
/// Stub program names installed into the fake bin directory.
pub const TEARDOWN_STUB_NAMES: [&str; 4] = [
    "id",
    TEARDOWN_SUDO_STUB_NAME,
    "docker",
    TEARDOWN_FIND_STUB_NAME,
];
/// Stub program name the teardown script invokes to inspect directories.
pub const TEARDOWN_FIND_STUB_NAME: &str = "find";
/// Failing find stub fixture name for inspection-failure regression tests.
pub const TEARDOWN_FAILING_FIND_STUB_NAME: &str = "find-failing";
/// Failing sudo stub fixture name for inspection-failure regression tests.
pub const TEARDOWN_FAILING_SUDO_STUB_NAME: &str = "sudo-failing";

/// Timestamp every op log test record carries.
pub const OP_LOG_TEST_TIMESTAMP: &str = "2026-12-29T03:04:05Z";
/// Actor op log test records are appended by.
pub const OP_LOG_TEST_ACTOR: &str = "tester";
/// Reference op log test records run against.
pub const OP_LOG_TEST_REFERENCE: &str = "main";
/// Plan id of the planned op log test record.
pub const OP_LOG_TEST_PLAN_ID: &str = "plan-1";
/// Result of the applied op log test record.
pub const OP_LOG_TEST_RESULT: &str = "succeeded";
/// Content the content-address store test keeps as its first artifact.
pub const OP_LOG_TEST_CONTENT: &[u8] = b"plan-bytes";
/// SHA-256 hex address of `OP_LOG_TEST_CONTENT`.
pub const OP_LOG_TEST_CONTENT_ADDRESS: &str =
    "2178cd82f3c3d2435b2514fbfb55ccff011970c7b070c0f45d505a3304e37c8b";
/// Hash of the first entry appended from `OP_LOG_TEST_TIMESTAMP` records.
pub const OP_LOG_TEST_FIRST_HASH: &str =
    "dde40c0145ef1aaf55a2ac8b3c3ae1c91c2720baf79db95709cd7ae844b4b967";

/// State directory name holding the op log test log file.
pub const OP_LOG_TEST_STATE_DIRECTORY_NAME: &str = "state";
/// File name of the op log test log file.
pub const OP_LOG_TEST_LOG_FILENAME: &str = "ops.jsonl";
/// Directory name holding op log test content artifacts.
pub const OP_LOG_TEST_ARTIFACTS_DIRECTORY_NAME: &str = "artifacts";
/// Length of one lowercase hex SHA-256 digest.
pub const OP_LOG_TEST_DIGEST_LENGTH: usize = 64;
/// Field name the strict-schema test adds to an entry.
pub const OP_LOG_TEST_UNKNOWN_FIELD: &str = "extra";

/// Result text replacing the real one in the tamper test.
pub const OP_LOG_TEST_TAMPERED_RESULT: &str = "failed";
/// Same-length timestamp replacing the real one in the restored-mtime tamper test.
pub const OP_LOG_TEST_TAMPERED_TIMESTAMP: &str = "2026-12-29T03:04:06Z";
/// Settle delay so a rewritten log file gets a new change time.
pub const OP_LOG_TEST_CTIME_SETTLE_MILLIS: u64 = 20;
/// Target name replacing the real one in the nested-detail tamper test.
pub const OP_LOG_TEST_TAMPERED_TARGET: &str = "evil";
/// Threads appending concurrently in the serialization test.
pub const OP_LOG_TEST_THREAD_COUNT: usize = 4;
/// Appends each concurrent thread makes in the serialization test.
pub const OP_LOG_TEST_APPENDS_PER_THREAD: usize = 2;
/// Symlink target name in the dangling-artifact test.
pub const OP_LOG_TEST_ELSEWHERE_NAME: &str = "elsewhere-bytes";
/// Truncated content written over one stored artifact in the repair test.
pub const OP_LOG_TEST_CORRUPT_CONTENT: &[u8] = b"partial";

/// Read bearer token configured in serve tests.
pub const SERVE_TEST_READ_TOKEN: &str = "read-token";
/// Write bearer token configured in serve tests.
pub const SERVE_TEST_WRITE_TOKEN: &str = "write-token";
/// Bind address configured in serve tests that never bind.
pub const SERVE_TEST_BIND_ADDRESS: &str = "127.0.0.1:8788";
/// Bind address with an invalid port for the bind-failure test.
pub const SERVE_TEST_INVALID_BIND_ADDRESS: &str = "127.0.0.1:99999";
/// Loopback host the socket serve test binds.
pub const SERVE_TEST_LOOPBACK_HOST: &str = "127.0.0.1";
/// Path that matches no serve route.
pub const SERVE_TEST_UNKNOWN_PATH: &str = "/nope";

/// Socket connect attempts in the serve socket test.
pub const SERVE_TEST_CONNECT_ATTEMPTS: usize = 50;
/// Delay between socket connect attempts in the serve socket test.
pub const SERVE_TEST_RETRY_DELAY_MILLIS: u64 = 20;
/// Read and write timeout of serve socket test connections.
pub const SERVE_TEST_IO_TIMEOUT_SECONDS: u64 = 2;
/// HTTP version the serve socket test expects to be rejected.
pub const SERVE_TEST_UNSUPPORTED_VERSION: &str = "HTTP/9.9";
/// Extra request-line field the serve socket test expects rejected.
pub const SERVE_TEST_EXTRA_REQUEST_FIELD: &str = "EXTRA";
/// Content-Length value of the duplicated-header socket requests.
pub const SERVE_TEST_ZERO_TEXT: &str = "0";
/// Transfer-Encoding value the serve socket test expects rejected.
pub const SERVE_TEST_CHUNKED_VALUE: &str = "chunked";
/// Padding header name of the serve header-cap boundary requests.
pub const SERVE_TEST_PAD_HEADER_NAME: &str = "X-Pad";
/// Bytes by which the over-cap request exceeds the serve header cap.
pub const SERVE_TEST_HEADER_OVERFLOW_BYTES: usize = 4;
/// Occurrences of Content-Length and Connection in one framed response.
pub const SERVE_TEST_EXPECTED_HEADER_COUNT: usize = 1;
/// Remote url configured in git sync tests.
pub const GIT_SYNC_TEST_REMOTE_URL: &str = "https://example.test/instance.git";
/// Commit id replayed by fake git outputs.
pub const GIT_SYNC_TEST_COMMIT_ID: &str = "abc123";
/// Reference the git sync tests expect to be unknown or invalid.
pub const GIT_SYNC_TEST_UNKNOWN_REFERENCE: &str = "missing-branch";
/// Author name of commits in the real-repository git sync test.
pub const GIT_SYNC_TEST_USER_NAME: &str = "Sync Tester";
/// Author email of commits in the real-repository git sync test.
pub const GIT_SYNC_TEST_USER_EMAIL: &str = "sync@example.test";
/// File tracked by the real-repository git sync test.
pub const GIT_SYNC_TEST_FILE_NAME: &str = "version.txt";
/// First content of the tracked file in the real-repository test.
pub const GIT_SYNC_TEST_FIRST_CONTENT: &str = "version-one";
/// Second content of the tracked file in the real-repository test.
pub const GIT_SYNC_TEST_SECOND_CONTENT: &str = "version-two";
/// Stale file planted in a replaced checkout destination.
pub const GIT_SYNC_TEST_STALE_NAME: &str = "stale.txt";
/// Checkout subdir name inside the git sync test destination roots.
pub const GIT_SYNC_TEST_CHECKOUT_NAME: &str = "checkout";
/// Full commit id of the stale checkout directory removed by prune.
pub const GIT_SYNC_TEST_STALE_COMMIT_ID: &str = "0123456789abcdef0123456789abcdef01234567";
/// Full commit id of the kept checkout directory.
pub const GIT_SYNC_TEST_KEPT_COMMIT_ID: &str = "fedcba9876543210fedcba9876543210fedcba98";
/// Full commit id of a commit-named file that is not a checkout directory.
pub const GIT_SYNC_TEST_FILE_COMMIT_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// Unrelated file name under the checkout root in prune tests.
pub const GIT_SYNC_TEST_UNRELATED_FILE_NAME: &str = "notes.txt";
/// Unrelated directory name under the checkout root in prune tests.
pub const GIT_SYNC_TEST_UNRELATED_DIRECTORY_NAME: &str = "manual";
/// Content planted in unrelated prune-test entries.
pub const GIT_SYNC_TEST_UNRELATED_CONTENT: &str = "keep-me";

/// Otti read token configured in serve status tests.
pub const SERVE_TEST_OTTI_READ_TOKEN: &str = "otti-read-token";
/// Applied label no declared target accounts for, in serve status tests.
pub const SERVE_TEST_ORPHAN_LABEL: &str = "workload:ghost";
pub const SERVE_TEST_ORPHAN_PROJECT: &str = "ghost";
pub const SERVE_TEST_ORPHAN_INGRESS_LABEL: &str = "ingress:retired-edge";
pub const WORKFLOW_TEST_REMOVAL_PROJECT: &str = "retired-app";
/// Unreachable Otti server url in serve status tests.
pub const SERVE_TEST_UNREACHABLE_OTTI_URL: &str = "http://127.0.0.1:1";
/// Host address before the edit in the serve diff test repository.
pub const SERVE_TEST_HOST_ADDRESS_BEFORE: &str = "192.0.2.10";
/// Host address after the edit in the serve diff test repository.
pub const SERVE_TEST_HOST_ADDRESS_AFTER: &str = "192.0.2.11";
/// Encoded tilde reference of the first commit in the serve diff test.
pub const SERVE_TEST_ENCODED_PARENT_REFERENCE: &str = "HEAD%7E1";
/// Graph revision served by the fake Otti graph server in status tests.
pub const SERVE_TEST_GRAPH_REVISION: &str = "test-revision";
/// Service segment of fake graph node public ids in status tests.
pub const SERVE_TEST_GRAPH_SERVICE_NAME: &str = "svc-1";
/// Service segment of the authelia sibling in ingress drift tests.
pub const SERVE_TEST_GRAPH_REDIS_SERVICE_NAME: &str = "redis";
/// Project segment of the unrelated fake graph node in status tests.
pub const SERVE_TEST_GRAPH_OTHER_PROJECT: &str = "other-project";
pub const SERVE_TEST_DRIFT_ORPHAN_PUBLIC_ID: &str = "ghost-host/other-project/svc-1";
pub const SERVE_TEST_DRIFT_WATCH_INTERVAL_SECONDS: u64 = 1;
/// Prefix of the stderr line reporting a drift watch failure.
pub const SERVE_TEST_DRIFT_WATCH_ERROR_PREFIX: &str = "drift watch failed:";
/// Delay letting a slow test connection enter the server before another request.
pub const SERVE_TEST_SLOW_CONNECTION_DELAY_MILLIS: u64 = 100;
/// Timeout waiting for the serve CLI child to report its stderr line.
pub const SERVE_TEST_PROCESS_OUTPUT_TIMEOUT_MILLIS: u64 = 5000;
/// Platform directory copied into the serve diff test repository.
pub const SERVE_TEST_PLATFORM_DIRECTORY_NAME: &str = "platform";
/// Ephemeral bind address of the fake graph server in serve tests.
pub const SERVE_TEST_EPHEMERAL_BIND_ADDRESS: &str = "127.0.0.1:0";
/// Scheme prefix of fake graph server urls in serve tests.
pub const SERVE_TEST_HTTP_URL_PREFIX: &str = "http://";
/// Read buffer size of the fake graph server in serve tests.
pub const SERVE_TEST_GRAPH_BUFFER_BYTES: usize = 1024;
/// Malformed graph body served in serve status tests.
pub const SERVE_TEST_MALFORMED_GRAPH_BODY: &str = "not-a-graph";
/// Broken instance document written by the serve diff render-failure test.
pub const SERVE_TEST_BROKEN_INSTANCE_TEXT: &str = ":\n- [\n";
/// Double-encoded parent reference in the serve diff test.
pub const SERVE_TEST_DOUBLE_ENCODED_PARENT_REFERENCE: &str = "HEAD%257E1";
/// Stale file content planted into a reused checkout in the serve diff test.
pub const SERVE_TEST_STALE_CHECKOUT_CONTENT: &str = "stale";
/// Git host API base url in workflow dispatcher tests.
pub const WORKFLOW_TEST_BASE_URL: &str = "https://gitea.example";
/// Owner and repository in workflow dispatcher tests.
pub const WORKFLOW_TEST_REPOSITORY: &str = "owner/repo";
/// Repository without an owner separator in workflow dispatcher tests.
pub const WORKFLOW_TEST_INVALID_REPOSITORY: &str = "noslash";
/// Workflow file name in workflow dispatcher tests.
pub const WORKFLOW_TEST_WORKFLOW_NAME: &str = "deploy.yml";
pub const DRIFT_TEST_LABEL_ALPHA: &str = "workload:alpha";
pub const DRIFT_TEST_LABEL_BETA: &str = "workload:beta";
pub const DRIFT_TEST_LABEL_GAMMA: &str = "workload:gamma";
pub const DRIFT_TEST_WATCHED_ETAG: &str = "rev-1";
pub const DRIFT_TEST_CURRENT_ETAG: &str = "rev-2";
pub const DRIFT_TEST_SERVER_URL: &str = "https://otti.example";
pub const WORKFLOW_TEST_EXCLUDED_PROJECT: &str = "legacy";
/// Run id existing before a dispatch in workflow dispatcher tests.
pub const WORKFLOW_TEST_EXISTING_RUN_ID: u64 = 41;
/// Run id created by a dispatch in workflow dispatcher tests.
pub const WORKFLOW_TEST_NEW_RUN_ID: u64 = 42;
/// Transport failure text in workflow dispatcher tests.
pub const WORKFLOW_TEST_TRANSPORT_ERROR: &str = "connection refused";
/// HTTP status text expected in workflow dispatcher errors.
pub const WORKFLOW_TEST_HTTP_STATUS_TEXT: &str = "500";
/// Unknown run status word in workflow dispatcher tests.
pub const WORKFLOW_TEST_UNKNOWN_STATUS: &str = "mystery";
/// Error text of the fake HTTP requester when no outcome is scripted.
pub const FAKE_HTTP_REQUESTER_EMPTY_MESSAGE: &str = "no scripted response";
/// Second new run id created by one dispatch in workflow dispatcher tests.
pub const WORKFLOW_TEST_SECOND_NEW_RUN_ID: u64 = 43;
/// Error text reported when one dispatch creates several new runs.
pub const WORKFLOW_TEST_AMBIGUOUS_TEXT: &str = "created 2 new runs";
/// Prefix of a transport error carrying a token in workflow dispatcher tests.
pub const WORKFLOW_TEST_TOKEN_ERROR_PREFIX: &str = "upstream rejected token ";
/// Malformed response body in workflow dispatcher tests.
pub const WORKFLOW_TEST_MALFORMED_BODY: &str = "not-json";
/// Unknown run conclusion word in workflow dispatcher tests.
pub const WORKFLOW_TEST_UNKNOWN_CONCLUSION: &str = "bogus";
/// Timed-out run conclusion word in workflow dispatcher tests.
pub const WORKFLOW_TEST_TIMED_OUT_CONCLUSION: &str = "timed_out";
/// HTTP requests made by the delayed-run discovery test.
pub const WORKFLOW_TEST_DISCOVERY_REQUEST_COUNT: usize = 4;
/// Workflow name needing quoting in workflow dispatcher tests.
pub const WORKFLOW_TEST_QUOTABLE_WORKFLOW_NAME: &str = "deploy workflow.yml";
/// Quoted form of the quotable workflow name in workflow dispatcher tests.
pub const WORKFLOW_TEST_QUOTED_WORKFLOW_NAME: &str = "deploy%20workflow.yml";
/// Repository needing quoting in workflow dispatcher tests.
pub const WORKFLOW_TEST_QUOTABLE_REPOSITORY: &str = "own er/repo";
/// Quoted form of the quotable repository in workflow dispatcher tests.
pub const WORKFLOW_TEST_QUOTED_REPOSITORY: &str = "own%20er/repo";
/// Run id returned by the fake apply dispatcher in serve tests.
pub const SERVE_TEST_APPLY_RUN_ID: &str = "run-42";
/// Stale plan digest presented by the serve apply conflict test.
pub const SERVE_TEST_APPLY_STALE_PLAN_ID: &str = "stale-plan";
/// Dispatch failure text of the failing fake apply dispatcher.
pub const SERVE_TEST_APPLY_DISPATCH_ERROR: &str = "dispatch boom";
/// Poll attempts while waiting for a background apply outcome in tests.
pub const SERVE_TEST_APPLY_WAIT_ATTEMPTS: u32 = 180;
/// Poll delay while waiting for a background apply outcome in tests.
pub const SERVE_TEST_APPLY_WAIT_DELAY_MILLIS: u64 = 10;
/// `down` compose subcommand.
pub const COMPOSE_DOWN_COMMAND: &str = "down";
/// Git `init` subcommand.
pub const GIT_INIT_ARG: &str = "init";
/// Git `init` initial branch flag.
pub const GIT_INIT_BRANCH_FLAG: &str = "-b";
/// Prefix of one long CLI flag name.
pub const CLI_FLAG_PREFIX: &str = "--";
/// Origin repository directory inside one serve test tempdir.
pub const SERVE_TEST_ORIGIN_DIRECTORY_NAME: &str = "origin";
/// Clone repository directory inside one serve test state directory.
pub const SERVE_TEST_REPOSITORY_DIRECTORY_NAME: &str = "repository";
/// Git `commit` subcommand.
pub const GIT_COMMIT_ARG: &str = "commit";
/// Git `-m` message flag.
pub const GIT_MESSAGE_ARG: &str = "-m";
/// Git `-c` configuration flag.
pub const GIT_CONFIG_FLAG: &str = "-c";
/// Git `--all` flag.
pub const GIT_ALL_FLAG: &str = "--all";
/// Git user name configuration key.
pub const GIT_USER_NAME_KEY: &str = "user.name";
/// Git user email configuration key.
pub const GIT_USER_EMAIL_KEY: &str = "user.email";
/// JSON key of the human id of one graph node document.
pub const GRAPH_NODE_PUBLIC_ID_KEY: &str = "public_id";
/// JSON key of the liveness state of one graph node document.
pub const GRAPH_NODE_STATE_KEY: &str = "state";
/// JSON key of the run list of one workflow runs document.
pub const WORKFLOW_RUNS_KEY: &str = "workflow_runs";
/// JSON key of the conclusion of one workflow run document.
pub const WORKFLOW_RUN_CONCLUSION_KEY: &str = "conclusion";
/// JSON key of the revision of one graph document.
pub const GRAPH_REVISION_KEY: &str = "revision";
/// JSON key of the nodes of one graph document.
pub const GRAPH_NODES_KEY: &str = "nodes";
