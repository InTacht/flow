# Maintainer commands. App developers do not use this file:
# they install once, then run `flow upgrade`.
# Note: scripts/release.sh is the legacy raw-Cargo release helper;
# .github/workflows/release.yml is the canonical xqua release workflow.
#
#   make dev            check and test the starter app
#   make verify         verify starter, showcase, UI, and static website
#   make test           run host-compatible workspace crate checks/tests
#   make release        bump, tag, build in dist/ (no upload)

BUMP ?= patch

.PHONY: dev engine verify test clean version bump tag release release-dry artifacts cli

dev:
	xqua task run example-starter-check
	xqua task run example-starter-test

engine: artifacts

artifacts:
	./scripts/release.sh artifacts

verify:
	xqua task run verify

# ceiling: xqua 0.4.0 lacks --exclude for multi-OS --workspace, revisit: xqua v0.5.0.
test:
	@os=$$(uname -s); \
	if [ "$$os" = "Darwin" ]; then \
		xqua check -p flow-platform-macos -p flow-macos-host -p flow-macos-app; \
	else \
		xqua task run test-linux; \
	fi

clean:
	xqua clean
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
