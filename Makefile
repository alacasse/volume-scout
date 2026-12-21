catalogs := $(patsubst po/%.po,build/locale/%/LC_MESSAGES/volume-scout.mo,$(wildcard po/*.po))

.PHONY: translations
translations: $(catalogs)

build/locale/%/LC_MESSAGES/volume-scout.mo: po/%.po
	mkdir -p $(@D)
	msgfmt --check -o $@ $<
