.PHONY: run build clean

build:
	cargo build --release

launch: build
	sudo ./target/release/hype launch

stop: build
	sudo ./target/release/hype stop

clean:
	cargo clean
