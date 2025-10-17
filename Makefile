.PHONY: build clean start stop launch attach

build:
	cargo build --release

start: build
	sudo ./target/release/hype start

stop: build
	sudo ./target/release/hype stop

launch: build
	sudo ./target/release/hype launch

attach: build
	sudo ./target/release/hype attach $(filter-out $@,$(MAKECMDGOALS))

clean:
	cargo clean

# This allows passing arguments to make attach
%:
	@:
