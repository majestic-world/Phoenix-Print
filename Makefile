PROGRAM_FILES_X86 := $(or ${ProgramFiles(x86)},${PROGRAMFILES(X86)})
ISCC ?= $(if $(shell where.exe -q ISCC.exe && echo found),ISCC.exe,$(PROGRAM_FILES_X86)/Inno Setup 6/ISCC.exe)

.PHONY: dist
dist:
	cargo build --locked --release --target-dir target
	"$(ISCC)" setup.iss
