PROGRAM_FILES_X86 := $(or ${ProgramFiles(x86)},${PROGRAMFILES(X86)})
ISCC ?= $(if $(shell where.exe -q ISCC.exe && echo found),ISCC.exe,$(PROGRAM_FILES_X86)/Inno Setup 6/ISCC.exe)

.PHONY: dist build release installer deploy deploy-preview
dist: release
	@$(MAKE) --no-print-directory installer

build: release

release:
	cargo build --locked --release --target-dir target

installer:
	"$(ISCC)" setup.iss

deploy deploy-preview:
	@pwsh -NoProfile -NonInteractive -File scripts/deploy.ps1 $(if $(filter deploy-preview,$@),-DryRun)
