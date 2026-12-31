"""Project the backend's normalized evidence and sort orders into Home rows."""


def highlights(entries, ids, tr):
    """Group backend markers from the fourth playback row in display order."""
    if not entries:
        return ""
    facts = {entry["id"]: tuple(entry["facts"]) for entry in entries}
    combinations = {}
    for opening in ids[3:]:
        if opening in facts:
            combinations.setdefault(facts[opening], []).append(opening)
    if not combinations:
        return ""
    notes = [tr("Highlights")]
    for values, openings in combinations.items():
        numbers = [f"#{opening}" for opening in openings[:2]]
        if len(openings) > 2:
            numbers.append(f"+{len(openings) - 2}")
        notes.append(f"{', '.join(numbers)}\u00a0{', '.join(values)}")
    return "  ·  ".join(notes)


def allocate(minimum, wanted, available):
    """Fit short readings first, then share any surplus among the three long fields."""
    widths = list(minimum)
    extra = max(0, available - sum(widths))
    order = sorted(range(len(widths)), key=lambda i: wanted[i] - widths[i])
    for n, i in enumerate(order):
        add = min(max(0, wanted[i] - widths[i]), extra // (len(widths) - n))
        widths[i] += add
        extra -= add
    for i in range(len(widths) - 3, len(widths)):
        add = extra // (len(widths) - i)
        widths[i] += add
        extra -= add
    return widths


def changes(measurement, reference):
    """Only compare shared facts. Rust defines the evidence for each column."""
    fields = measurement["facts"]
    if reference is None:
        return [False] * len(fields)
    return [
        any(left[key] != right[key] for key in left.keys() & right.keys())
        for left, right in zip(fields, reference["facts"], strict=True)
    ]


def layout(group, pin, sort, reverse, grouped, isolate):
    """Use backend order and equivalence classes, leaving the pin outside groups."""
    rows = {m["id"]: m for m in group["measurements"]}
    classes = {i: ids[0] for ids in group["identical"] for i in ids}
    reference = rows.get(pin)
    groups = [] if reference is None else [[pin]]
    leaders = {}
    changed = incomplete = same = 0
    orders = group["orders"]
    order = orders[sort][int(reverse)] if 0 <= sort < len(orders) else sorted(rows)
    for opening in order:
        if opening not in rows:
            continue
        leader = classes.get(opening, opening)
        if reference is not None:
            if opening == pin:
                continue
            if leader == classes.get(pin, pin):
                same += 1
                if isolate:
                    continue
            elif any(changes(rows[opening], reference)):
                changed += 1
            else:
                incomplete += 1
        key = leader if grouped else opening
        if key not in leaders:
            leaders[key] = []
            groups.append(leaders[key])
        leaders[key].append(opening)
    return groups, changed, incomplete, same


def matches(group, query):
    if query.startswith("#") and query.isascii() and query[1:].isdigit():
        return query in group["opening_terms"]
    return query in group["search"]
