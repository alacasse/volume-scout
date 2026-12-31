"""Track a selection across live Home updates in GTK character offsets."""


def selection_offsets(old, new, anchor, cursor, *, report=False):
    """Return the new anchor and cursor in the original direction, if identifiable."""
    start, end = sorted((anchor, cursor))
    if not 0 <= start < end <= len(old):
        return None
    selected = old[start:end]
    if new.startswith(old[:end]):
        return anchor, cursor
    if new.endswith(old[start:]):
        shift = len(new) - len(old)
    elif old.count(selected) == new.count(selected) == 1:
        shift = new.index(selected) - start
    elif report and _line_count(old) == _line_count(new):
        # Both ceilings can change around two identical channel lists.
        # Keep the same line and character column only if the text still fits.
        line = old.count("\n", 0, start)
        column = start - old.rfind("\n", 0, start) - 1
        lines = new.split("\n")
        if column > len(lines[line]):
            return None
        offset = sum(len(part) + 1 for part in lines[:line]) + column
        if not new.startswith(selected, offset):
            return None
        shift = offset - start
    else:
        return None
    return anchor + shift, cursor + shift


def _line_count(text):
    return text.count("\n") + int(bool(text) and not text.endswith("\n"))
