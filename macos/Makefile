.PHONY: build app run clean

build:
	swift build

app:
	./scripts/bundle.sh release

run: app
	open build/llm-stats.app

clean:
	swift package clean
	rm -rf build
