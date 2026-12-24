.PHONY: format lint upgrade-dependencies build debug release run clean test

# make build|run [debug|release]
# - debug, the default: builds fast, and checks for overflows
# - release: optimised, for daily use
ifneq ($(filter release,$(MAKECMDGOALS)),)
PROFILE=--release
endif
export BUILD_COMMIT=$(shell git rev-parse HEAD)

format:
	@cargo fmt

lint:
	@cargo fmt --check
	@cargo clippy --all-targets --locked -- -D warnings

upgrade-dependencies:
	@cargo update

build:
	@cargo build --locked $(PROFILE)

debug release: build
	@:

run:
	@cargo run --locked $(PROFILE) -- run

clean:
	@cargo clean

test:
	@cargo test --locked
