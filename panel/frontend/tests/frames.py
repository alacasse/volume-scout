"""Synthetic v1 snapshots shared by transport and validation tests."""


def update(**changes):
    group = dict(opening_terms=[], summary="", differences="", search="", highlights=[],
                 orders=[], identical=[], titles=[""] * 8, measurements=[])
    snapshot = dict(freshness="unknown", apps=[], history=[], profiles=[],
                    unattributed=None, unattributed_group=group)
    return dict(status="offline", status_text="", status_detail="", warnings="",
                startup_errors="", history_failed=False, save_error=None,
                profile_diagnostic=None, profile_warning=False, editable=True,
                saves=1, scanning=False, can_add_studio=False, scan_status="",
                snapshot=snapshot, recent=[]) | changes
