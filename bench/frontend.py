"""Check Python tests by name, with GTK cases restricted to the private display."""

import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest


HEADLESS = """
test_history.HistoryTests.test_compact_captions_preserve_tracking_and_search
test_history.HistoryTests.test_hash_number_matches_only_the_live_opening_in_scope_and_counts
test_history.HistoryTests.test_journal_scope_and_header_follow_identity_not_just_opening_or_name
test_history.HistoryTests.test_mixed_reception_counts_once_and_keeps_context_under_each_filter
test_history.HistoryTests.test_multi_channel_summary_includes_late_changes
test_history.HistoryTests.test_same_reception_can_amend_one_opening_without_affecting_another
test_history.HistoryTests.test_structured_links_and_search_preserve_both_views
test_home.MeasurementTests.test_exact_playback_search
test_home.MeasurementTests.test_partial_positions_and_links_compare_only_proven_facts
test_home.MeasurementTests.test_pin_and_isolation_follow_backend_order_and_matches
test_home.MeasurementTests.test_short_columns_and_surplus
test_home_measurements.HighlightTests.test_fourth_playback_and_first_seen_combinations
test_home_measurements.HighlightTests.test_missing_order_and_unclassified_rows_stay_visible
test_home_measurements.HighlightTests.test_only_last_playback_adds_a_zero_ceiling
test_home_measurements.SelectionTests.test_repeated_channel_line_between_changing_ceilings
test_home_measurements.SelectionTests.test_repeated_gain_at_each_end
test_home_measurements.SelectionTests.test_unique_selection_moves_and_missing_selection_clears
test_i18n.CatalogTests.test_catalog_format_and_coverage
test_i18n.CatalogTests.test_contexts_substitutions_and_fallback
test_i18n.CatalogTests.test_resource_only_language_and_plural_rules
test_preferences.PreferencesTests.test_demo_read_only_and_unavailable_language
test_preferences.PreferencesTests.test_failed_restart_keeps_observing
test_preferences.PreferencesTests.test_failure_rolls_back_and_cancels_close
test_preferences.PreferencesTests.test_favorite_failure_suppresses_prompt_in_either_order
test_preferences.PreferencesTests.test_last_change_waits_for_confirmation
test_preferences.PreferencesTests.test_preference_reply_cannot_finish_a_favorite
test_preferences.PreferencesTests.test_prompt_only_after_final_effective_language_change
test_preferences.PreferencesTests.test_restart_frame_finishes_an_accepted_refresh
test_preferences.PreferencesTests.test_restart_waits_for_favorite_and_rechecks_unseen_events
test_preferences.PreferencesTests.test_save_outcomes_are_independent_even_when_closing
test_profiles.LookupTests.test_exact_keys_are_distinct_from_free_search
test_profiles.LookupTests.test_only_the_current_opening_can_supply_its_criteria
test_profiles.LookupTests.test_translated_missing_origin
test_profiles.LookupTests.test_unknown_or_masked_scans_never_supply_rows
test_protocol.ProtocolTests.test_bad_startup_stops_before_importing_gtk
test_protocol.ProtocolTests.test_eof_stops_the_channel
test_protocol.ProtocolTests.test_line_framing_and_strict_utf8
test_protocol.ProtocolTests.test_one_outstanding_exchange_and_large_frames_on_pipes
test_protocol.ProtocolTests.test_restart_requires_explicit_request_and_saved_language
test_protocol.SessionTests.test_close_waits_for_save_and_stays_open_on_failure
test_protocol.SessionTests.test_immediate_demo_result_then_quit_ack
test_protocol.SessionTests.test_invalid_session_is_never_applied
test_protocol.SessionTests.test_lost_save_never_confirms_or_waits_for_quit
test_protocol.SessionTests.test_refresh_waits_for_frame_after_acceptance
test_protocol.SessionTests.test_rejected_favorite_does_not_close
test_protocol.SessionTests.test_save_completion_can_arrive_on_a_refresh
test_protocol.SessionTests.test_studio_requires_an_available_demo_and_no_earlier_click
test_wire.WireTests.test_fixed_width_measurements_and_nested_fact_variants
test_wire.WireTests.test_history_pairs_are_tagged_and_typed
test_wire.WireTests.test_idle_and_save_acknowledgements_require_explicit_null
test_wire.WireTests.test_only_successful_preferences_report_the_next_language
test_wire.WireTests.test_optional_readings_preserve_zero_false_and_unknown
test_wire.WireTests.test_saved_language_can_outlive_a_catalog
""".split()

GRAPHICAL = """
test_focus.FocusTests.test_explicit_input_cancels_pending_focus_and_reveal
test_focus.FocusTests.test_manual_scroll_survives_restoration_until_explicit_reveal
test_focus.FocusTests.test_queued_tabs_keep_order_until_an_explicit_click
test_focus.FocusTests.test_rapid_reflows_preserve_first_range_and_active_end
test_focus.FocusTests.test_tab_traverses_from_original_label_on_each_side_of_remap
test_history.HistoryWidgetTests.test_comparison_gauges_share_scale_and_style
test_history.HistoryWidgetTests.test_hidden_withdrawal_clears_details_without_selecting_a_neighbour
test_history.HistoryWidgetTests.test_journal_scope_restores_window_and_import_independently
test_history.HistoryWidgetTests.test_link_repair_replaces_open_disclosure_then_withdrawal_clears_it
test_history.HistoryWidgetTests.test_mixed_event_expiry_replaces_facts_and_filter_counts
test_history.HistoryWidgetTests.test_mute_and_tracking_ignore_translated_labels
test_history.HistoryWidgetTests.test_only_a_single_tracking_transition_omits_its_subtitle
test_history.HistoryWidgetTests.test_theme_keeps_filtered_row_and_disclosure
test_history.JournalRestartTests.test_later_preserves_zen_selection_and_restart_warns_even_when_filtered
test_home.HomeTests.test_accessible_states_track_drawers_pin_and_playback_groups
test_home.HomeTests.test_both_meters_show_zero_unknown_unity_and_overflow
test_home.HomeTests.test_closed_wide_playback_releases_its_widgets
test_home.HomeTests.test_comparison_plurals_and_channel_decimals
test_home.HomeTests.test_filter_preserves_drawer_selection_and_scoped_actions
test_home.HomeTests.test_filtered_reference_is_not_reassigned
test_home.HomeTests.test_last_gain_context_is_independent_of_ceiling
test_home.HomeTests.test_live_report_preserves_second_line_and_direction
test_home.HomeTests.test_live_theme_preserves_pin_and_redraws_meters
test_home.HomeTests.test_sources_follow_identity_and_profile_keys
test_home.HomeTests.test_unattributed_playback_has_no_journal_or_implicit_identity
test_home.HomeTests.test_unknown_activity_and_saving_disable_independent_controls
test_home_reading.DrawerTests.test_exact_factors_only_when_rounded_in_playbacks
test_home_reading.DrawerTests.test_received_order_without_confirmed_stereo
test_home_reading.DrawerTests.test_stereo_selection_defers_reflow_in_both_views
test_preferences.DialogTests.test_desktop_identity_and_bundled_icon
test_preferences.DialogTests.test_native_and_legacy_dialogs
test_preferences.DialogTests.test_restart_dialog_tracks_all_events_and_close_is_later
test_preferences.DialogTests.test_rollback_restores_unavailable_language_in_reopened_preferences
test_preferences.DialogTests.test_theme_changes_are_live_and_language_waits
test_preferences.DialogTests.test_unpainted_warning_is_not_consent_to_discard_the_journal
test_profiles.ProfilesTests.test_context_is_independent_of_global_search_and_scroll
test_profiles.ProfilesTests.test_empty_first_scan_then_visible_settings
test_profiles.ProfilesTests.test_exact_match_survives_a_missing_profile_but_not_a_closed_opening
test_profiles.ProfilesTests.test_free_search_survives_loss_of_source
test_profiles.ProfilesTests.test_global_selection_and_offset_survive_a_lookup_on_the_same_key
test_profiles.ProfilesTests.test_refresh_button_tracks_the_session_across_navigation
test_profiles.ProfilesTests.test_refresh_warnings_unknowns_and_shared_keys
test_profiles.ProfilesTests.test_resize_preserves_selectable_labels
test_profiles.ProfilesTests.test_theme_switch_keeps_the_selected_key_and_search
test_profiles.ProfilesTests.test_zen_exact_criterion_is_independent_of_pasted_text
test_window.WindowTests.test_compact_tabs_keep_whole_words_with_large_text
test_window.WindowTests.test_diagnostics_remain_selectable_and_warning_is_nonblocking
test_window.WindowTests.test_favorite_blocks_duplicate_requests_and_keeps_saving_status
test_window.WindowTests.test_label_selection_survives_focus_transfer
test_window.WindowTests.test_long_tab_translation_drives_the_breakpoint_in_both_directions
test_window.WindowTests.test_navigation_waits_for_data_and_applies_once_per_activation
test_window.WindowTests.test_only_visited_pages_receive_each_new_frame_while_hidden
test_window.WindowTests.test_palette_contrast_and_style_preserve_navigation_and_selection
test_window.WindowTests.test_shortcuts_and_return_to_origin
test_window_demo.DemoTests.test_demo_controls
test_window_demo.DemoTests.test_studio_availability
""".split()


class Results(unittest.TextTestResult):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.passed = set()

    def addSuccess(self, test):
        self.passed.add(test.id())
        super().addSuccess(test)


def check_entry_point(lang):
    # Match the launcher's private startup settings. A second poll proves
    # the production UI accepted the first reply without corrupting stdout.
    languages = json.loads(Path("/po/LINGUAS.json").read_text(encoding="utf-8"))
    settings = dict(appearance="system", language="system", lang=lang, languages=languages,
                    version="1.0.0", license="MIT", error=None, editable=True)
    command = [sys.executable, "-I", "-B", "/frontend", "--demo", "--preferences", json.dumps(settings)]
    with tempfile.TemporaryDirectory() as cwd, subprocess.Popen(
        command, cwd=cwd, env=dict(os.environ, LANGUAGE=lang),
        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
    ) as child:
        try:
            for _ in range(2):
                if json.loads(child.stdout.readline()) != {"v": 1, "op": "poll"}:
                    raise RuntimeError("unexpected demo request on stdout")
                reply = dict(v=1, lang=lang, demo=True, ok=True, error=None,
                             pending=False, quit=False, update=None)
                child.stdin.write(json.dumps(reply).encode("utf-8") + b"\n")
                child.stdin.flush()
            print("Demo entry point exchanged JSON from", cwd, lang, flush=True)
        finally:
            child.terminate()


def abort_callback(*exc):
    # PyGObject logs callback exceptions outside unittest. A failed callback
    # may also be responsible for stopping a nested GTK loop. Fail the private
    # test subprocess immediately instead of hanging until the bench timeout.
    sys.__excepthook__(*exc)
    sys.stderr.flush()
    os._exit(1)


def main():
    private = bool(sys.argv[1:])
    if private:
        runpy.run_path("/bench/run.py")["check_inside"]("/run/relay", sys.argv[1:], panel=True)
        sys.excepthook = abort_callback
        for lang in ("en", "fr"):
            check_entry_point(lang)
        os.environ["VOLUME_SCOUT_TEST_DISPLAY"] = "1"
        parent = Path("/")
    else:
        os.environ.pop("VOLUME_SCOUT_TEST_DISPLAY", None)
        parent = Path(__file__).resolve().parents[1] / "panel"
    sys.path.insert(0, str(parent))
    if private:
        runpy.run_path("/bench/preferences.py")["check_selector"]()
    suite = unittest.defaultTestLoader.discover(str(parent / "frontend/tests"))
    result = unittest.TextTestRunner(verbosity=2, resultclass=Results).run(suite)
    expected = set(HEADLESS + GRAPHICAL)
    if len(expected) != len(HEADLESS) + len(GRAPHICAL):
        sys.exit("Duplicate frontend test registration")
    skipped = {test.id() for test, _ in result.skipped}
    if not result.wasSuccessful() or skipped != (set() if private else set(GRAPHICAL)):
        sys.exit(f"Frontend test failure or unexpected skips: {sorted(skipped)}")
    missing = expected - skipped - result.passed
    extra = result.passed - expected
    if missing or extra or result.testsRun != len(expected):
        sys.exit(f"Frontend test mismatch: missing {sorted(missing)}, unregistered {sorted(extra)}, "
                 f"ran {result.testsRun} of {len(expected)}")


if __name__ == "__main__":
    main()
