PYTHON ?= python3
BUILD_SCRIPT := scripts/build.py

.PHONY: all build clean help schema

all: build

build:
	@$(PYTHON) $(BUILD_SCRIPT) build

clean:
	@cargo clean

schema:
	@cargo run --bin schema --features schema

help:
	@echo "Necron-Prism Build Tool"
	@echo "Primary entrypoints:"
	@echo "  python scripts/build.py      - Interactive build wizard"
	@echo "Compatibility make targets:"
	@echo "  make build        - Run the default binary build wrapper"
	@echo "  make schema       - Generate config.schema.json"
	@echo "  make clean   - Run cargo clean"
