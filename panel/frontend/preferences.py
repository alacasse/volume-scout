"""Per-window choices and acknowledgements, independent of favorite writes."""

from dataclasses import dataclass

from .i18n import inventory


def defaults(lang="en"):
    """The private test launcher runs in the C locale without a settings file."""
    return dict(appearance="system", language="system", lang=lang, languages=inventory(),
                version="", license="", error=None, editable=True)


@dataclass(frozen=True)
class Choices:
    appearance: str
    language: str


class Preferences:
    def __init__(self, settings, demo, send, changed):
        self.languages = {item["id"]: item["name"] for item in settings["languages"]}
        self.editable = settings["editable"]
        self.error = self._initial_error = settings["error"]
        self.demo = demo
        self.send = send
        self.changed = changed
        self.current = self.confirmed = Choices(settings["appearance"], settings["language"])
        self.next_lang = settings["lang"]
        self.pending = None

    def choose(self, appearance, language):
        choices = Choices(appearance, language)
        if (not self.editable or self.current == choices
                or appearance not in ("system", "light", "dark")
                or (language not in ("system", self.confirmed.language)
                    and language not in self.languages)):
            return
        self.current = choices
        if self.demo:
            self.confirmed = choices
        else:
            self._submit()
        self.changed()

    def _submit(self):
        if self.pending or self.current == self.confirmed:
            return
        request = dict(v=1, op="preferences", appearance=self.current.appearance,
                       language=self.current.language)
        if self.send(request):
            self.pending = self.current
        else:
            self.current = self.confirmed

    def finish(self, error, next_lang):
        if self.pending is None:
            raise ValueError("Unexpected preferences reply")
        submitted, self.pending = self.pending, None
        if error is not None:
            self.current = self.confirmed
            self.error = error
        else:
            self.confirmed = submitted
            self.next_lang = next_lang
            # Changing appearance must not erase an unavailable language.
            unavailable = submitted.language != "system" and submitted.language not in self.languages
            self.error = self._initial_error if unavailable else None
            self._submit()
        self.changed()
