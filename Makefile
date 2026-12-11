# Maintainer commands. App developers do not use this file:
# they install with curl once, then run `flow upgrade`.
#
#   make dev            check and test the starter app
#   make release        bump, tag, build in dist/ (no upload)

BUMP ?= patch

.PHONY: dev engine verify test clean version bump tag release release-dry artifacts cli

dev:
	xqua exec -p flow-command --bin flow -- check examples/starter
	xqua exec -p flow-command --bin flow -- test examples/starter

engine: artifacts

artifacts:
	./scripts/release.sh artifacts

verify:
	xqua exec -p flow-command --bin flow -- check examples/starter
	xqua exec -p flow-command --bin flow -- test examples/starter
	xqua exec -p flow-command --bin flow -- check examples/play

test:
	# The whole workspace, engine crates included.
	xqua test --workspace

clean:
	rm -rf target dist

version:
	./scripts/release.sh version

bump:
	BUMP=$(BUMP) ./scripts/release.sh bump

tag:
	./scripts/release.sh tag

release:
	BUMP=$(BUMP) ./scripts/release.sh release

cli:
	./scripts/release.sh cli

release-dry:
	BUMP=$(BUMP) DRY_RUN=1 ./scripts/release.sh release
