SHELL := /bin/bash

.PHONY: run check test fmt clippy snapshot bundle dev-core vendor-core

run:
	cargo run

dev-core:
	./scripts/fetch-core.sh

vendor-core:
	./scripts/vendor-core.sh

check:
	cargo check --workspace --all-targets

test:
	cargo test --workspace

fmt:
	cargo fmt --all

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

snapshot:
	cargo run -p meow-desktop --features snapshot --example snapshot -- \
		http://127.0.0.1:9090 /tmp/meow-desktop.png

bundle:
	./scripts/package-macos.sh
