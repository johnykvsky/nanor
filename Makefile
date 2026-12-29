# Installs for the current user by default. For everyone:
#   make build && sudo make install PREFIX=/usr/local
PREFIX ?= $(HOME)/.local
BIN     = target/release/nanorust
FILE   ?=

.DEFAULT_GOAL := help
.PHONY: help run build test lint fmt check bench install uninstall clean

help: ## Show this list
	@awk -F ':.*## ' '/^[a-z]+:.*## / {printf "  make %-10s %s\n", $$1, $$2}' $(MAKEFILE_LIST)

run: ## Build and start (make run FILE=notes.txt)
	cargo run --release -- $(if $(FILE),"$(FILE)")

build: ## Build the optimised app
	cargo build --release --locked

test: ## Run all tests
	cargo test --locked

lint: ## Check formatting and common mistakes
	cargo fmt --all --check
	cargo clippy --all-targets --locked -- -D warnings

fmt: ## Format the code
	cargo fmt --all

check: lint test ## Everything to run before a push

bench: build ## Compare with nano (needs nano and python3)
	python3 bench/compare.py $(BIN)

# Doesn't build by itself, so that "sudo make install" never runs cargo as root.
# Without "install -D", which macOS does not have.
install: ## Install the built app
	@test -x $(BIN) || { echo "Run 'make build' first."; exit 1; }
	install -d "$(DESTDIR)$(PREFIX)/bin"
	install -m755 $(BIN) "$(DESTDIR)$(PREFIX)/bin/nanorust"

uninstall: ## Remove the app (settings are kept)
	rm -f "$(DESTDIR)$(PREFIX)/bin/nanorust"

clean: ## Delete build files (target/)
	cargo clean
