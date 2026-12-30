"""History sources, selection and search. No GTK or I/O."""

from dataclasses import dataclass

from .history_rows import captions, channel_title, link_aliases, link_groups, link_heading, link_receipts

FILTERS = ("all", "gain", "ceiling", "links", "mute", "channels", "map", "tracking")


@dataclass(frozen=True)
class Row:
    # A reception can affect more than one opening. Imported file indices
    # live in a different namespace and imply no attribution.
    key: tuple[int, int] | int
    app: int | None
    record: dict
    regular: str
    compact: str | None
    search: str

    @classmethod
    def live(cls, key, event, tr):
        record = event["record"]
        regular, compact = captions(record, tr)
        terms = record["search"]
        if record["comparison"] is not None:
            terms += " " + regular.lower()
            if compact:
                terms += " " + compact.lower()
            if title := channel_title(record, tr):
                terms += " " + title.lower()
        links = record["links"]
        if links is not None:
            title, notes = link_heading(tr, links)
            extra = [title, *notes, *link_aliases(tr, links, record["time"])]
            extra.extend([tr("No. {number}", number=links["event"]), tr("Event reading"), tr("Event date")])
            if links["destinations"]:
                extra.append(tr("Playback ports → destination ports"))
            if links["kind"] == "change":
                extra.extend([tr("Visible links"), tr("Total")])
            if links["after_count"] == 0:
                extra.append(tr("No visible links"))
            extra.extend(text for _, text in link_receipts(tr, links))
            for name, group, items in link_groups(tr, links):
                extra.append(name)
                for _, channel, before, after, ports in items:
                    extra.extend([channel, before or "", after, ports])
                if group:
                    extra.append(group)
            terms += " " + " ".join(extra).lower()
        return cls(key, event["app"], record, regular, compact, terms)

    @classmethod
    def imported(cls, entry):
        record = entry["record"]
        return cls(entry["index"], None, record, record["change"], None, record["search"])


def reconcile(previous, events, tr):
    """Retain widget identity only if all evidence survived this update."""
    cached = {row.key: row for row in previous}
    result = []
    for event in events:
        key = (event["received"], event["opening"])
        prior = cached.get(key)
        if prior is not None and prior.app == event["app"] and prior.record == event["record"]:
            result.append(prior)
        else:
            result.append(Row.live(key, event, tr))
    return result


def opening_query(query):
    # A huge number is still an exact lookup, never a substring search.
    digits = query[1:]
    if query.startswith("#") and digits.isascii() and digits.isdigit():
        return digits.lstrip("0") or "0"
    return None


@dataclass
class Page:
    """Window and import persist while a card's journal is open."""

    app: int | None = None
    query: str = ""
    category: int = 0
    oldest_first: bool = False
    selected: tuple[int, int] | int | None = None
    offset: float = 0
    detail_offset: float = 0

    def matching(self, rows):
        query = self.query.strip().lower()
        opening = opening_query(query)
        counts = [0] * len(FILTERS)
        shown = []
        total = 0
        for row in rows:
            if self.app is not None and self.app != row.app:
                continue
            total += 1
            if opening is not None and isinstance(row.key, tuple):
                if str(row.key[1]) != opening:
                    continue
            elif query not in row.search:
                continue
            # A mixed reception counts once in All and in each retained
            # category. Count the searched scope before filtering.
            flags = row.record["filters"]
            counts[0] += 1
            for index, active in enumerate(flags, 1):
                counts[index] += active
            if not self.category or flags[self.category - 1]:
                shown.append(row)
        if self.oldest_first:
            shown.reverse()
        return total, counts, shown

    def selection(self, shown, rows, refiltered):
        # A withdrawal or expiry must never silently select a neighbour.
        if self.selected is not None:
            for index, row in enumerate(shown):
                if row.key == self.selected:
                    return index
            if not refiltered or not any(r.key == self.selected for r in rows):
                return None
        return 0 if shown else None

    def common_identity(self, shown):
        if not shown or shown[0].app is None:
            return None
        first = shown[0]
        opening = first.key[1]
        if self.app is None and opening_query(self.query.strip()) != str(opening):
            return None
        title = first.record["title"]
        # Attribution and even the displayed name can change on one opening.
        if all(
            row.app == first.app and row.key[1] == opening and row.record["title"] == title
            for row in shown
        ):
            return f"{title} · {first.record['playback']}"
        return None
