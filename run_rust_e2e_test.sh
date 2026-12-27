#!/usr/bin/env bash
set -euo pipefail

export RPIMONITOR_E2E_SUT=rust

cargo build -p rpimonitord

# Enable each test individually once its behaviour is implemented in Rust.
run_tests() {
    local target="$1"
    shift
    cargo test --manifest-path tests/rust-e2e/Cargo.toml --test "$target" -- "$@" --exact
}

run_tests cli_help \
    short_help_option_displays_usage_on_stderr \
    long_help_option_displays_usage_on_stderr

run_tests cli_options \
    short_version_option_prints_version_to_stderr \
    long_version_option_prints_version_to_stderr \
    short_addr_option_sets_web_server_bind_address \
    long_addr_option_sets_web_server_bind_address \
    short_delay_option_sets_check_interval \
    long_delay_option_sets_check_interval \
    short_noserver_option_disables_web_server \
    long_noserver_option_disables_web_server \
    short_port_option_sets_web_server_port \
    long_port_option_sets_web_server_port \
    short_readonly_option_enables_readonly_mode \
    long_readonly_option_enables_readonly_mode \
    short_timeout_option_sets_command_timeout \
    long_timeout_option_sets_command_timeout \
    short_verbose_option_is_accepted \
    double_verbose_option_is_accepted \
    triple_verbose_option_is_accepted \
    keep_option_preserves_existing_log_file \
    long_logfile_option_creates_custom_log_file \
    short_logfile_option_creates_custom_log_file \
    combined_cli_options_are_reflected_in_configuration_dump \
    zero_values_are_resolved_by_configuration_defaults

run_tests configuration_cli \
    comments_and_blank_lines_are_ignored_when_loading_configuration \
    included_configuration_is_loaded_after_the_parent_file \
    combined_interval_is_visible_in_the_loaded_configuration \
    nested_keys_and_values_containing_equals_are_preserved \
    long_show_option_prints_configuration_dump_and_loglevel

run_tests configuration_defaults \
    readonly_show_mode_exposes_documented_daemon_defaults \
    explicit_daemon_settings_override_defaults \
    missing_configuration_file_reports_the_open_error

run_tests configuration_loadfile \
    dotted_keys_sharing_an_index_are_grouped_into_one_entry \
    reusing_an_index_in_a_second_file_appends_instead_of_overwriting \
    indexed_configuration_entries_are_kept_in_order \
    menu_uses_default_labels_when_status_and_statistics_titles_are_missing \
    nested_indexed_status_content_is_preserved_in_order \
    nested_numeric_configuration_keys_build_nested_arrays \
    dynamic_rrd_declarations_are_preserved_in_loaded_configuration \
    addon_without_title_is_omitted_from_the_menu \
    dynamic_intervals_set_maxinterval_and_missing_intervals_use_default \
    missing_configuration_file_reports_an_error \
    equals_signs_inside_values_are_not_treated_as_key_separators \
    include_directive_loads_additional_configuration_file \
    nested_status_fields_and_dynamic_regex_are_preserved

run_tests monitor_extraction \
    multiple_capture_groups_and_postprocessing_rules_are_loaded \
    matching_expression_and_default_are_kept_in_the_loaded_configuration \
    arithmetic_postprocessing_expression_is_loaded_without_modification

run_tests interval_lcm \
    maxinterval_equals_lcm_of_all_dynamic_intervals \
    maxinterval_with_single_dynamic_metric_equals_that_interval \
    maxinterval_of_two_coprime_intervals_equals_their_product

run_tests alert_config \
    alert_configuration_fields_appear_in_show_dump

run_tests daemonize \
    show_mode_with_background_flag_does_not_create_pid_file

run_tests configuration_equivalence \
    perl_and_rust_load_the_same_configuration_tree \
    perl_and_rust_load_the_same_included_configuration_tree
