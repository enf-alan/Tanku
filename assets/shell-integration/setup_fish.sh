#!/bin/bash
# Tanku Fish Setup Script
# Configures a "batteries-included" Fish environment using Tanku's bundled resources.
# It is designed to be safe: can be re-run at any time.

set -euo pipefail

UPDATE_ONLY=false
for arg in "$@"; do
	case "$arg" in
	--update-only)
		UPDATE_ONLY=true
		;;
	esac
done

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[0;33m'
BLUE='\033[0;34m'
BOLD='\033[1m'
NC='\033[0m'

# Configuration
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# Thin entrypoint: delegate to `tanku init` whenever possible.
if [[ "${TANKU_INIT_INTERNAL:-0}" != "1" ]]; then
	if [[ -n "${TANKU_BIN:-}" && -x "${TANKU_BIN}" ]]; then
		exec "${TANKU_BIN}" init --shell fish "$@"
	fi

	for candidate in \
		"$SCRIPT_DIR/../MacOS/tanku" \
		"/Applications/Tanku.app/Contents/MacOS/tanku" \
		"$HOME/Applications/Tanku.app/Contents/MacOS/tanku"; do
		if [[ -x "$candidate" ]]; then
			exec "$candidate" init --shell fish "$@"
		fi
	done
fi

# Resolve resources directory
if [[ -d "$SCRIPT_DIR/vendor" ]]; then
	RESOURCES_DIR="$SCRIPT_DIR"
elif [[ -d "$SCRIPT_DIR/../vendor" ]]; then
	RESOURCES_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
elif [[ -d "/Applications/Tanku.app/Contents/Resources/vendor" ]]; then
	RESOURCES_DIR="/Applications/Tanku.app/Contents/Resources"
elif [[ -d "$HOME/Applications/Tanku.app/Contents/Resources/vendor" ]]; then
	RESOURCES_DIR="$HOME/Applications/Tanku.app/Contents/Resources"
else
	echo -e "${YELLOW}Error: Could not locate Tanku resources (vendor directory missing).${NC}"
	exit 1
fi

VENDOR_DIR="$RESOURCES_DIR/vendor"
if [[ -n "${TANKU_VENDOR_DIR:-}" && -d "${TANKU_VENDOR_DIR}" ]]; then
	VENDOR_DIR="${TANKU_VENDOR_DIR}"
fi

TOOL_INSTALL_SCRIPT="$SCRIPT_DIR/install_cli_tools.sh"
if [[ ! -f "$TOOL_INSTALL_SCRIPT" ]]; then
	TOOL_INSTALL_SCRIPT="$RESOURCES_DIR/install_cli_tools.sh"
fi

USER_CONFIG_DIR="$HOME/.config/tanku/fish"
TANKU_INIT_FILE="$USER_CONFIG_DIR/tanku.fish"
TANKU_TMUX_DIR="$HOME/.config/tanku/tmux"
TANKU_TMUX_FILE="$TANKU_TMUX_DIR/tanku.tmux.conf"
STARSHIP_CONFIG="$HOME/.config/starship.toml"
YAZI_CONFIG_DIR="$HOME/.config/yazi"
YAZI_CONFIG_FILE="$YAZI_CONFIG_DIR/yazi.toml"
YAZI_KEYMAP_FILE="$YAZI_CONFIG_DIR/keymap.toml"
YAZI_THEME_FILE="$YAZI_CONFIG_DIR/theme.toml"
YAZI_FLAVORS_DIR="$YAZI_CONFIG_DIR/flavors"
YAZI_WRAPPER_FILE="$USER_CONFIG_DIR/bin/yazi"
TANKU_YAZI_THEME_MARKER_START="# ===== Tanku Yazi Flavor (managed) ====="
TANKU_YAZI_THEME_MARKER_END="# ===== End Tanku Yazi Flavor (managed) ====="
FISH_CONF_D_DIR="$HOME/.config/fish/conf.d"
FISH_CONF_D_FILE="$FISH_CONF_D_DIR/tanku.fish"
TMUXRC="$HOME/.tmux.conf"
BACKUP_SUFFIX=".tanku-backup-$(date +%s)"
TMUXRC_BACKED_UP=0

if [[ -d "$SCRIPT_DIR/yazi-flavors" ]]; then
	TANKU_YAZI_FLAVOR_SOURCE_DIR="$SCRIPT_DIR/yazi-flavors"
else
	TANKU_YAZI_FLAVOR_SOURCE_DIR="$RESOURCES_DIR/yazi-flavors"
fi

backup_tmuxrc_once() {
	if [[ -f "$TMUXRC" ]] && [[ "$TMUXRC_BACKED_UP" -eq 0 ]]; then
		cp "$TMUXRC" "$TMUXRC$BACKUP_SUFFIX"
		TMUXRC_BACKED_UP=1
	fi
}

# Keep dotfile links intact and replace their final target only after a complete
# write. Copy its permissions before writing into a temporary sibling file.
write_through() {
	if [[ ! -L "$2" ]]; then
		mv "$1" "$2"
		return
	fi
	local target="$2" link tmp hops=0
	while [[ -L "$target" ]]; do
		hops=$((hops + 1))
		[[ "$hops" -le 40 ]] || return 1
		link="$(readlink "$target")" || return 1
		if [[ "$link" == /* ]]; then
			target="$link"
		else
			target="$(dirname "$target")/$link"
		fi
	done
	tmp="$(mktemp "$(dirname "$target")/.tanku-write.XXXXXX")" || return 1
	if { [[ ! -e "$target" ]] || cp -p "$target" "$tmp"; } &&
		cat "$1" >"$tmp" && mv "$tmp" "$target"; then
		rm -f "$1"
	else
		rm -f "$tmp"
		return 1
	fi
}

default_tanku_config_path() {
	if [[ -n "${XDG_CONFIG_HOME:-}" ]]; then
		printf '%s\n' "${XDG_CONFIG_HOME}/tanku/tanku.lua"
	else
		printf '%s\n' "${HOME}/.config/tanku/tanku.lua"
	fi
}

active_tanku_config_path() {
	if [[ -n "${TANKU_CONFIG_FILE:-}" ]]; then
		printf '%s\n' "${TANKU_CONFIG_FILE}"
	else
		default_tanku_config_path
	fi
}

system_tanku_flavor() {
	local flavor="kaku-dark"
	if command -v defaults >/dev/null 2>&1; then
		local appearance
		appearance="$(defaults read -g AppleInterfaceStyle 2>/dev/null || true)"
		if [[ "$appearance" != "Dark" ]]; then
			flavor="kaku-light"
		fi
	fi
	printf '%s\n' "$flavor"
}

resolve_tanku_flavor_from_config() {
	local config_file="$1"
	local system_flavor
	system_flavor="$(system_tanku_flavor)"

	if [[ -f "$config_file" ]]; then
		local scheme_line
		scheme_line="$(
			awk '
				/^[[:space:]]*--/ { next }
				/^[[:space:]]*config\.color_scheme[[:space:]]*=/ { print; exit }
			' "$config_file"
		)"
		if [[ -n "$scheme_line" ]]; then
			if [[ "$scheme_line" == *"Kaku Light"* || "$scheme_line" == *"Pure White"* ]]; then
				printf '%s\n' "kaku-light"
				return
			fi
			if [[ "$scheme_line" == *"Kaku Dark"* || "$scheme_line" == *"Tanku Theme"* ]]; then
				printf '%s\n' "kaku-dark"
				return
			fi
			if [[ "$scheme_line" == *"'Auto'"* || "$scheme_line" == *'"Auto"'* ]]; then
				printf '%s\n' "$system_flavor"
				return
			fi
			if [[ "$scheme_line" == *get_appearance* ]]; then
				printf '%s\n' "$system_flavor"
				return
			fi
			printf '%s\n' "kaku-dark"
			return
		fi
	fi

	printf '%s\n' "$system_flavor"
}

current_tanku_yazi_flavor() {
	resolve_tanku_flavor_from_config "$(active_tanku_config_path)"
}

tanku_yazi_theme_block() {
	local flavor="${1:-$(current_tanku_yazi_flavor)}"
	cat <<EOF
$TANKU_YAZI_THEME_MARKER_START
[flavor]
dark = "$flavor"
light = "$flavor"
$TANKU_YAZI_THEME_MARKER_END
EOF
}

is_legacy_tanku_yazi_theme_file() {
	if [[ ! -f "$YAZI_THEME_FILE" ]]; then
		return 1
	fi

	if grep -Fq '# Tanku-aligned theme for Yazi 26.x' "$YAZI_THEME_FILE"; then
		return 0
	fi
	local normalized expected
	normalized="$(sed -e 's/[[:space:]]*$//' -e '/^[[:space:]]*$/d' "$YAZI_THEME_FILE")"
	expected=$'[mgr]\nborder_symbol = "│"\nborder_style = { fg = "#555555" }\n[indicator]\npadding = { open = "", close = "" }'
	[[ "$normalized" == "$expected" ]]
}

# yazi >= 26.5.6 rejects a `$schema` key in its config files; the supported
# form is a `#:schema <url>` comment. Older Tanku versions wrote the key, which
# makes yazi fail to start, so rewrite those lines in existing user configs.
migrate_yazi_schema_headers() {
	local file tmp_file
	for file in "$YAZI_THEME_FILE" "$YAZI_KEYMAP_FILE" "$YAZI_CONFIG_FILE"; do
		[[ -f "$file" && -w "$file" ]] || continue
		grep -Eq '^[[:space:]]*"?\$schema"?[[:space:]]*=' "$file" || continue
		tmp_file="$(mktemp "${TMPDIR:-/tmp}/tanku-yazi-schema.XXXXXX")" || continue
		if sed -E \
			-e 's|^[[:space:]]*"?\$schema"?[[:space:]]*=[[:space:]]*"([^"]+)".*$|#:schema \1|' \
			-e '/^[[:space:]]*"?\$schema"?[[:space:]]*=/d' \
			"$file" >"$tmp_file"; then
			write_through "$tmp_file" "$file"
			echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Migrated yazi \$schema key to #:schema comment ${NC}($(basename "$file"))${NC}"
		else
			rm -f "$tmp_file"
		fi
	done
}

sync_tanku_yazi_flavors() {
	if [[ ! -d "$TANKU_YAZI_FLAVOR_SOURCE_DIR" ]]; then
		echo -e "${YELLOW}Warning: bundled Yazi flavors are missing at $TANKU_YAZI_FLAVOR_SOURCE_DIR.${NC}"
		return
	fi

	mkdir -p "$YAZI_FLAVORS_DIR"

	local flavor source_dir target_dir
	for flavor in kaku-dark.yazi kaku-light.yazi; do
		source_dir="$TANKU_YAZI_FLAVOR_SOURCE_DIR/$flavor"
		target_dir="$YAZI_FLAVORS_DIR/$flavor"

		if [[ ! -d "$source_dir" ]]; then
			echo -e "${YELLOW}Warning: missing bundled Yazi flavor $source_dir.${NC}"
			continue
		fi

		if [[ ! -f "$source_dir/flavor.toml" ]]; then
			echo -e "${YELLOW}Warning: flavor.toml missing in $source_dir.${NC}"
			continue
		fi

		mkdir -p "$target_dir"
		cp "$source_dir/flavor.toml" "$target_dir/flavor.toml"
	done

	echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Refreshed Tanku yazi flavors ${NC}(dark + light)${NC}"
}

ensure_tanku_yazi_theme() {
	mkdir -p "$YAZI_CONFIG_DIR"
	if [[ -e "$YAZI_THEME_FILE" && ! -w "$YAZI_THEME_FILE" ]]; then
		echo -e "  ${YELLOW}!${NC} ${BOLD}Config${NC}      Skipped yazi theme ${NC}($YAZI_THEME_FILE is read-only)${NC}"
		return
	fi
	local managed_flavor
	managed_flavor="$(current_tanku_yazi_flavor)"

	if [[ ! -f "$YAZI_THEME_FILE" ]] || is_legacy_tanku_yazi_theme_file; then
		cat <<EOF >"$YAZI_THEME_FILE"
#:schema https://yazi-rs.github.io/schemas/theme.json

# Tanku manages the [flavor] section below so Yazi matches the current Tanku theme.
# Add your own theme overrides in other sections if needed.
$(tanku_yazi_theme_block "$managed_flavor")
EOF
		echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Initialized yazi theme ${NC}(managed Tanku flavor: $managed_flavor)${NC}"
		return
	fi

	if grep -Eq '^[[:space:]]*\[flavor\][[:space:]]*$' "$YAZI_THEME_FILE" && ! grep -Fq "$TANKU_YAZI_THEME_MARKER_START" "$YAZI_THEME_FILE"; then
		echo -e "  ${BLUE}•${NC} ${BOLD}Config${NC}      Preserved existing yazi [flavor] section ${NC}(user-managed)${NC}"
		return
	fi

	local tmp_theme
	tmp_theme="$(mktemp "${TMPDIR:-/tmp}/tanku-yazi-theme.XXXXXX")"

	awk -v start="$TANKU_YAZI_THEME_MARKER_START" -v end="$TANKU_YAZI_THEME_MARKER_END" '
		index($0, start) { skip = 1; next }
		index($0, end)   { skip = 0; next }
		!skip { print }
	' "$YAZI_THEME_FILE" >"$tmp_theme"

	{
		cat "$tmp_theme"
		printf '\n'
		tanku_yazi_theme_block "$managed_flavor"
		printf '\n'
	} >"${tmp_theme}.next"

	rm -f "$tmp_theme"
	if cmp -s "${tmp_theme}.next" "$YAZI_THEME_FILE"; then
		rm -f "${tmp_theme}.next"
		return
	fi
	write_through "${tmp_theme}.next" "$YAZI_THEME_FILE"
	echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Updated yazi theme ${NC}(managed Tanku flavor: $managed_flavor)${NC}"
}

install_yazi_wrapper() {
	# The yazi wrapper for fish lives in fish/bin/ but its content is shell-agnostic bash.
	cat <<'EOF' >"$YAZI_WRAPPER_FILE"
#!/bin/bash
set -euo pipefail

YAZI_THEME_FILE="${HOME}/.config/yazi/theme.toml"
MARKER_START="# ===== Tanku Yazi Flavor (managed) ====="
MARKER_END="# ===== End Tanku Yazi Flavor (managed) ====="
WRAPPER_PATH="${BASH_SOURCE[0]}"
WRAPPER_DIR="$(cd "$(dirname "$WRAPPER_PATH")" && pwd)"

system_tanku_flavor() {
	local flavor="kaku-dark"
	if command -v defaults >/dev/null 2>&1; then
		local appearance
		appearance="$(defaults read -g AppleInterfaceStyle 2>/dev/null || true)"
		if [[ "$appearance" != "Dark" ]]; then
			flavor="kaku-light"
		fi
	fi
	printf '%s\n' "$flavor"
}

default_tanku_config_path() {
	if [[ -n "${XDG_CONFIG_HOME:-}" ]]; then
		printf '%s\n' "${XDG_CONFIG_HOME}/tanku/tanku.lua"
	else
		printf '%s\n' "${HOME}/.config/tanku/tanku.lua"
	fi
}

active_tanku_config_path() {
	if [[ -n "${TANKU_CONFIG_FILE:-}" ]]; then
		printf '%s\n' "${TANKU_CONFIG_FILE}"
	else
		default_tanku_config_path
	fi
}

resolve_tanku_flavor_from_config() {
	local config_file="$1"
	local system_flavor
	system_flavor="$(system_tanku_flavor)"

	if [[ -f "$config_file" ]]; then
		local scheme_line
		scheme_line="$(
			awk '
				/^[[:space:]]*--/ { next }
				/^[[:space:]]*config\.color_scheme[[:space:]]*=/ { print; exit }
			' "$config_file"
		)"
		if [[ -n "$scheme_line" ]]; then
			if [[ "$scheme_line" == *"Kaku Light"* || "$scheme_line" == *"Pure White"* ]]; then
				printf '%s\n' "kaku-light"
				return
			fi
			if [[ "$scheme_line" == *"Kaku Dark"* || "$scheme_line" == *"Tanku Theme"* ]]; then
				printf '%s\n' "kaku-dark"
				return
			fi
			if [[ "$scheme_line" == *"'Auto'"* || "$scheme_line" == *'"Auto"'* ]]; then
				printf '%s\n' "$system_flavor"
				return
			fi
			if [[ "$scheme_line" == *get_appearance* ]]; then
				printf '%s\n' "$system_flavor"
				return
			fi
			printf '%s\n' "kaku-dark"
			return
		fi
	fi

	printf '%s\n' "$system_flavor"
}

current_flavor() {
	resolve_tanku_flavor_from_config "$(active_tanku_config_path)"
}

# Keep dotfile links intact and replace their final target only after a complete
# write. Copy its permissions before writing into a temporary sibling file.
write_through() {
	if [[ ! -L "$2" ]]; then
		mv "$1" "$2"
		return
	fi
	local target="$2" link tmp hops=0
	while [[ -L "$target" ]]; do
		hops=$((hops + 1))
		[[ "$hops" -le 40 ]] || return 1
		link="$(readlink "$target")" || return 1
		if [[ "$link" == /* ]]; then
			target="$link"
		else
			target="$(dirname "$target")/$link"
		fi
	done
	tmp="$(mktemp "$(dirname "$target")/.tanku-write.XXXXXX")" || return 1
	if { [[ ! -e "$target" ]] || cp -p "$target" "$tmp"; } &&
		cat "$1" >"$tmp" && mv "$tmp" "$target"; then
		rm -f "$1"
	else
		rm -f "$tmp"
		return 1
	fi
}

managed_block() {
	local flavor="$1"
	cat <<BLOCK
$MARKER_START
[flavor]
dark = "$flavor"
light = "$flavor"
$MARKER_END
BLOCK
}

ensure_theme() {
	local flavor="$1"
	mkdir -p "$(dirname "$YAZI_THEME_FILE")"
	if [[ -e "$YAZI_THEME_FILE" && ! -w "$YAZI_THEME_FILE" ]]; then
		return
	fi

	if [[ ! -f "$YAZI_THEME_FILE" ]]; then
		cat <<BLOCK >"$YAZI_THEME_FILE"
#:schema https://yazi-rs.github.io/schemas/theme.json

# Tanku manages the [flavor] section below so Yazi matches the current Tanku theme.
$(managed_block "$flavor")
BLOCK
		return
	fi

	if grep -Eq '^[[:space:]]*\[flavor\][[:space:]]*$' "$YAZI_THEME_FILE" && ! grep -Fq "$MARKER_START" "$YAZI_THEME_FILE"; then
		return
	fi

	local tmp_theme
	tmp_theme="$(mktemp "${TMPDIR:-/tmp}/tanku-yazi-wrapper.XXXXXX")"
	awk -v start="$MARKER_START" -v end="$MARKER_END" '
		index($0, start) { skip = 1; next }
		index($0, end)   { skip = 0; next }
		!skip { print }
	' "$YAZI_THEME_FILE" >"$tmp_theme"

	{
		cat "$tmp_theme"
		printf '\n'
		managed_block "$flavor"
		printf '\n'
	} >"${tmp_theme}.next"

	rm -f "$tmp_theme"
	if cmp -s "${tmp_theme}.next" "$YAZI_THEME_FILE"; then
		rm -f "${tmp_theme}.next"
		return
	fi
	write_through "${tmp_theme}.next" "$YAZI_THEME_FILE"
}

# yazi >= 26.5.6 rejects a `$schema` key in its config files; older Tanku
# versions wrote one, so rewrite it to the supported `#:schema` comment.
migrate_schema_headers() {
	local file tmp_file
	for file in "$YAZI_THEME_FILE" "${HOME}/.config/yazi/keymap.toml"; do
		[[ -f "$file" && -w "$file" ]] || continue
		grep -Eq '^[[:space:]]*"?\$schema"?[[:space:]]*=' "$file" || continue
		tmp_file="$(mktemp "${TMPDIR:-/tmp}/tanku-yazi-schema.XXXXXX")" || continue
		if sed -E \
			-e 's|^[[:space:]]*"?\$schema"?[[:space:]]*=[[:space:]]*"([^"]+)".*$|#:schema \1|' \
			-e '/^[[:space:]]*"?\$schema"?[[:space:]]*=/d' \
			"$file" >"$tmp_file"; then
			write_through "$tmp_file" "$file"
		else
			rm -f "$tmp_file"
		fi
	done
}

resolve_real_yazi() {
	local candidate

	# Check PATH first so any package manager (MacPorts, Nix, etc.) is found
	local path_entry
	IFS=':' read -r -a path_entries <<< "${PATH:-}"
	for path_entry in "${path_entries[@]}"; do
		[[ -z "$path_entry" || "$path_entry" == "$WRAPPER_DIR" ]] && continue
		candidate="$path_entry/yazi"
		if [[ -x "$candidate" && "$candidate" != "$WRAPPER_PATH" ]]; then
			printf '%s\n' "$candidate"
			return 0
		fi
	done

	# Fallback to well-known install locations for GUI-launched shells
	# where PATH may be minimal
	for candidate in /opt/homebrew/bin/yazi /usr/local/bin/yazi /opt/local/bin/yazi; do
		if [[ -x "$candidate" && "$candidate" != "$WRAPPER_PATH" ]]; then
			printf '%s\n' "$candidate"
			return 0
		fi
	done

	return 1
}

main() {
	local flavor real_bin
	migrate_schema_headers
	flavor="$(current_flavor)"
	ensure_theme "$flavor"

	if ! real_bin="$(resolve_real_yazi)"; then
		echo "yazi not found. Install it with: brew install yazi" >&2
		exit 127
	fi

	exec "$real_bin" "$@"
}

main "$@"
EOF
	chmod +x "$YAZI_WRAPPER_FILE"
	echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Installed yazi wrapper ${NC}(theme sync before launch)${NC}"
}

# Ensure vendor resources exist
if [[ ! -d "$VENDOR_DIR" ]]; then
	echo -e "${YELLOW}Error: Vendor resources not found in $VENDOR_DIR${NC}"
	exit 1
fi

install_tanku_terminfo() {
	if [[ "${TANKU_SKIP_TERMINFO_BOOTSTRAP:-0}" == "1" ]]; then
		return
	fi

	local target_dir="$HOME/.terminfo"
	local compiled_entry="$RESOURCES_DIR/terminfo/6b/kaku"
	local source_entry=""

	if infocmp kaku >/dev/null 2>&1; then
		if [[ -f "$compiled_entry" && -f "$target_dir/6b/kaku" ]]; then
			cmp -s "$compiled_entry" "$target_dir/6b/kaku" && return
		elif [[ ! -f "$target_dir/6b/kaku" ]] || [[ "$(infocmp kaku 2>/dev/null)" == *'Se=\E[0 q'* ]]; then
			return
		fi
	fi

	if [[ -f "$compiled_entry" ]]; then
		local tmp_entry="$target_dir/6b/.kaku.$$"
		if mkdir -p "$target_dir/6b" 2>/dev/null && cp "$compiled_entry" "$tmp_entry" 2>/dev/null && mv -f "$tmp_entry" "$target_dir/6b/kaku" 2>/dev/null; then
			if infocmp kaku >/dev/null 2>&1; then
				echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Installed kaku terminfo ${NC}(~/.terminfo)${NC}"
				return
			fi
		else
			rm -f "$tmp_entry" 2>/dev/null || true
			echo -e "${YELLOW}Warning: could not copy compiled terminfo entry to ~/.terminfo, continuing.${NC}"
		fi
	fi

	for candidate in \
		"$RESOURCES_DIR/../termwiz/data/kaku.terminfo" \
		"$SCRIPT_DIR/../../termwiz/data/kaku.terminfo"; do
		if [[ -f "$candidate" ]]; then
			source_entry="$candidate"
			break
		fi
	done

	if [[ -n "$source_entry" ]]; then
		if ! command -v tic >/dev/null 2>&1; then
			echo -e "${YELLOW}Warning: tic not found, skipping kaku terminfo install.${NC}"
			return
		fi

		mkdir -p "$target_dir"
		if tic -x -o "$target_dir" "$source_entry" >/dev/null 2>&1 && infocmp kaku >/dev/null 2>&1; then
			echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Installed kaku terminfo ${NC}(~/.terminfo)${NC}"
			return
		fi
	fi

	echo -e "${YELLOW}Warning: failed to install kaku terminfo automatically.${NC}"
}

install_tanku_terminfo

echo -e "${BOLD}Setting up Tanku Fish Shell Environment${NC}"

# 1. Prepare User Config Directory
mkdir -p "$USER_CONFIG_DIR"
mkdir -p "$USER_CONFIG_DIR/bin"

# 2. Optional external tools bootstrap (Homebrew-managed)
if [[ "${TANKU_SKIP_TOOL_BOOTSTRAP:-0}" != "1" ]]; then
	if [[ -f "$TOOL_INSTALL_SCRIPT" ]]; then
		if ! bash "$TOOL_INSTALL_SCRIPT"; then
			echo -e "${YELLOW}Warning: optional CLI tool bootstrap failed.${NC}"
		fi
	else
		echo -e "${YELLOW}Warning: missing tool bootstrap script at $TOOL_INSTALL_SCRIPT${NC}"
	fi
fi

# Copy Starship Config (if not exists)
if [[ ! -f "$STARSHIP_CONFIG" ]]; then
	if [[ -f "$VENDOR_DIR/starship.toml" ]]; then
		mkdir -p "$(dirname "$STARSHIP_CONFIG")"
		cp "$VENDOR_DIR/starship.toml" "$STARSHIP_CONFIG"
		echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Initialized starship.toml ${NC}(~/.config/starship.toml)${NC}"
	fi
# Tanku V0.10.0 to V0.22.0 shipped starship.toml with its Nerd Font icons
# stripped (#573). A copy still byte-identical to one of those is Tanku's own
# file, not the user's, so replace it; an edited or symlinked file stays.
elif [[ -f "$VENDOR_DIR/starship.toml" && ! -L "$STARSHIP_CONFIG" ]]; then
	case "$(shasum -a 256 "$STARSHIP_CONFIG" 2>/dev/null | cut -d' ' -f1)" in
	caa19df094ad871e773ec5746f8a2eade7d9136968e66f5145fe05126d60b987 | 4a2e314883441596c25e7fe6a37dd10a18421c774bee2217f41239a3790c0637)
		if cp "$VENDOR_DIR/starship.toml" "$STARSHIP_CONFIG"; then
			echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Restored starship.toml icons ${NC}(~/.config/starship.toml)${NC}"
		fi
		;;
	esac
fi

# Repair yazi configs written by older Tanku versions before touching them.
migrate_yazi_schema_headers

# Initialize Yazi configs if not yet created
if [[ ! -f "$YAZI_CONFIG_FILE" ]]; then
	mkdir -p "$YAZI_CONFIG_DIR"
	cat <<EOF >"$YAZI_CONFIG_FILE"
[mgr]
ratio = [3, 3, 10]

[preview]
max_width = 2000
max_height = 2400

[opener]
edit = [
  { run = "\${EDITOR:-vim} %s", desc = "edit", for = "unix", block = true },
]
EOF
	echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Initialized yazi.toml ${NC}(~/.config/yazi/yazi.toml)${NC}"
fi

# Add breathing room below the path without replacing user customizations.
if [[ ! -e "$YAZI_CONFIG_DIR/init.lua" && ! -L "$YAZI_CONFIG_DIR/init.lua" && ! -L "$YAZI_CONFIG_DIR" ]]; then
	mkdir -p "$YAZI_CONFIG_DIR"
	if [[ -w "$YAZI_CONFIG_DIR" ]]; then
		cat <<'EOF' >"$YAZI_CONFIG_DIR/init.lua"
-- Leave one row between the path and file columns.
local root_layout = Root.layout
function Root:layout()
  root_layout(self)
  local body = #self._chunks - 1
  if self._chunks[body].h < 2 then
    return
  end
  for i = 2, body do
    local area = self._chunks[i]
    self._chunks[i] = ui.Rect {
      x = area.x, y = area.y + 1, w = area.w,
      h = area.h - (i == body and 1 or 0),
    }
  end
end
EOF
	fi
fi

if [[ ! -f "$YAZI_KEYMAP_FILE" ]]; then
	mkdir -p "$YAZI_CONFIG_DIR"
	cat <<EOF >"$YAZI_KEYMAP_FILE"
#:schema https://yazi-rs.github.io/schemas/keymap.json

[mgr]
prepend_keymap = [
  { on = "e", run = "open", desc = "Edit or open selected files" },
  { on = "o", run = "open", desc = "Edit or open selected files" },
  { on = "<Enter>", run = "enter", desc = "Enter the child directory" },
]
EOF
	echo -e "  ${GREEN}✓${NC} ${BOLD}Config${NC}      Initialized yazi keymap ${NC}(~/.config/yazi/keymap.toml)${NC}"
fi

sync_tanku_yazi_flavors
ensure_tanku_yazi_theme
install_yazi_wrapper

# 3. Configure tmux (Optional)
TMUX_SOURCE_LINE='source-file "$HOME/.config/tanku/tmux/tanku.tmux.conf" # Tanku tmux Integration'

write_tanku_tmux_file() {
	mkdir -p "$TANKU_TMUX_DIR"
	cat <<'EOF' >"$TANKU_TMUX_FILE"
# Tanku tmux Integration - DO NOT EDIT MANUALLY
# This file is managed by Tanku.app. Any changes may be overwritten.

set -g mouse on
bind-key -n S-WheelUpPane if-shell -F '#{pane_in_mode}' 'send-keys -X -N 5 scroll-up' 'copy-mode -e -u'
bind-key -n S-WheelDownPane if-shell -F '#{pane_in_mode}' 'send-keys -X -N 5 scroll-down' ''
EOF
	echo -e "  ${GREEN}✓${NC} ${BOLD}Script${NC}      Generated managed tmux integration"
}

normalize_tanku_tmux_source_line() {
	if [[ ! -f "$TMUXRC" ]]; then
		return
	fi
	if [[ -e "$TMUXRC" && ! -w "$TMUXRC" ]]; then
		return
	fi

	local tmp_file
	tmp_file="$(mktemp "${TMPDIR:-/tmp}/tanku-tmuxrc.XXXXXX")"

	if awk -v source_line="$TMUX_SOURCE_LINE" '
BEGIN { replaced = 0; extra = 0 }
{
	if ($0 ~ /^[[:space:]]*#/ ) {
		print
		next
	}

	if ($0 ~ /^[[:space:]]*source-file[[:space:]]+/ &&
	    $0 ~ /tanku\/tmux\/tanku\.tmux\.conf/) {
		if (!replaced) {
			print source_line
			replaced = 1
		} else {
			extra++
		}
		next
	}

	print
}
END {
	if (replaced && extra > 0) {
		exit 2
	} else if (replaced) {
		exit 0
	}
	exit 3
}
' "$TMUXRC" >"$tmp_file"; then
		if ! cmp -s "$TMUXRC" "$tmp_file"; then
			backup_tmuxrc_once
			write_through "$tmp_file" "$TMUXRC"
			echo -e "  ${GREEN}✓${NC} ${BOLD}Integrate${NC}   Updated Tanku source line in .tmux.conf"
		else
			rm -f "$tmp_file"
		fi
	else
		local awk_status="$?"
		if [[ "$awk_status" == "2" ]]; then
			if ! cmp -s "$TMUXRC" "$tmp_file"; then
				backup_tmuxrc_once
				write_through "$tmp_file" "$TMUXRC"
				echo -e "  ${GREEN}✓${NC} ${BOLD}Integrate${NC}   Removed duplicate Tanku source line(s) from .tmux.conf"
			else
				rm -f "$tmp_file"
			fi
		else
			rm -f "$tmp_file"
			if [[ "$awk_status" != "3" ]]; then
				echo -e "${YELLOW}Warning: failed to normalize Tanku source line in .tmux.conf; leaving it unchanged.${NC}"
			fi
		fi
	fi
}

has_tanku_tmux_source_line() {
	if [[ ! -f "$TMUXRC" ]]; then
		return 1
	fi

	if grep -Fqx "$TMUX_SOURCE_LINE" "$TMUXRC"; then
		return 0
	fi

	grep -Eq '^[[:space:]]*source-file[[:space:]].*tanku/tmux/tanku\.tmux\.conf([[:space:]]|$)' "$TMUXRC"
}

ensure_tanku_tmux_integration() {
	local tmux_cmd=""
	if command -v tmux >/dev/null 2>&1; then
		tmux_cmd="tmux"
	elif [[ -x /opt/homebrew/bin/tmux ]]; then
		tmux_cmd=/opt/homebrew/bin/tmux
	elif [[ -x /usr/local/bin/tmux ]]; then
		tmux_cmd=/usr/local/bin/tmux
	elif [[ -x /opt/local/bin/tmux ]]; then
		tmux_cmd=/opt/local/bin/tmux
	fi

	if [[ -z "$tmux_cmd" ]]; then
		echo -e "  ${BLUE}•${NC} ${BOLD}Integrate${NC}   Skipped tmux integration ${NC}(tmux not found)${NC}"
		return
	fi

	write_tanku_tmux_file
	normalize_tanku_tmux_source_line

	if has_tanku_tmux_source_line; then
		echo -e "  ${GREEN}✓${NC} ${BOLD}Integrate${NC}   Already linked in .tmux.conf"
	elif [[ -e "$TMUXRC" && ! -w "$TMUXRC" ]]; then
		echo -e "  ${YELLOW}!${NC} ${BOLD}Integrate${NC}   .tmux.conf is read-only (symlink or permission). Add manually:"
		echo -e "              $TMUX_SOURCE_LINE"
	else
		backup_tmuxrc_once
		if [[ -f "$TMUXRC" && -s "$TMUXRC" ]]; then
			echo "" >>"$TMUXRC"
		fi
		echo "$TMUX_SOURCE_LINE" >>"$TMUXRC"
		echo -e "  ${GREEN}✓${NC} ${BOLD}Integrate${NC}   Successfully patched .tmux.conf"
	fi
}

ensure_tanku_tmux_integration

# 4. Generate Tanku Fish Init File
cat <<'EOF' >"$TANKU_INIT_FILE"
# Tanku Fish Integration - DO NOT EDIT MANUALLY
# This file is managed by Tanku.app. Any changes may be overwritten.

# === PATH ===
fish_add_path "$HOME/.config/tanku/fish/bin"

# Kaku installed beside Tanku keeps every shell outside Tanku.
if test -f "$HOME/.config/kaku/fish/kaku.fish"; and test "$TERM_PROGRAM" != Tanku
    if not set -q TMUX; or not set -q TANKU_SESSION
        exit 0
    end
end

# === Tanku session ===
# tmux rewrites TERM_PROGRAM, so a tmux session started from Tanku needs the
# exported marker to still count as Tanku. Other terminals set their own
# TERM_PROGRAM, so a leaked marker is dropped there (#503).
if test "$TERM_PROGRAM" = "Tanku"
    set -gx TANKU_SESSION 1
else if not set -q TMUX
    set -e TANKU_SESSION
end
set -l _tanku_in_tanku 0
if test "$TERM_PROGRAM" = "Tanku"; or begin; set -q TMUX; and set -q TANKU_SESSION; end
    set _tanku_in_tanku 1
end

# === Starship prompt ===
# Tanku-only by default; TANKU_PROMPT_EVERYWHERE=1 opts it into every terminal.
if begin; test $_tanku_in_tanku = 1; or set -q TANKU_PROMPT_EVERYWHERE; end; and command -q starship
    starship init fish | source
end

# === Zoxide ===
if command -q zoxide
    zoxide init fish | source
end

# === SSH TERM fix ===
# Auto-set TERM to xterm-256color for SSH connections since remote hosts
# typically lack the kaku terminfo entry. Also add IdentitiesOnly=yes when
# the 1Password SSH agent is active, matching the zsh integration; set
# TANKU_SSH_SKIP_1PASSWORD_FIX=1 to disable. Guard: keep a user-defined ssh
# function untouched.
if not functions -q ssh
function ssh
    set -l _tanku_extra
    if not set -q TANKU_SSH_SKIP_1PASSWORD_FIX
        switch "$SSH_AUTH_SOCK"
            case '*1password*' '*2BUA8C4S2C*'
                if not string match -q -- '*IdentitiesOnly=*' $argv
                    set _tanku_extra -oIdentitiesOnly=yes
                end
        end
    end
    if test "$TERM" = kaku; and not set -q TANKU_SSH_SKIP_TERM_FIX
        TERM=xterm-256color command ssh $_tanku_extra $argv
    else
        command ssh $_tanku_extra $argv
    end
end
end

# === mosh TERM fix ===
# mosh-server inherits TERM on the remote side, so mosh needs the same
# terminfo fallback as ssh.
if command -q mosh; and not functions -q mosh
function mosh
    if test "$TERM" = kaku; and not set -q TANKU_SSH_SKIP_TERM_FIX
        TERM=xterm-256color command mosh $argv
    else
        command mosh $argv
    end
end
end

# === sudo TERM fix ===
# sudo resets TERMINFO_DIRS, so root processes may fail with "unknown terminal tanku".
function sudo
    if test "$TERM" = kaku; and not set -q TANKU_SUDO_SKIP_TERM_FIX
        TERM=xterm-256color command sudo $argv
    else
        command sudo $argv
    end
end

# === OSC 7: Working directory reporting ===
function __tanku_osc7 --on-event fish_prompt
    printf '\033]7;file://%s%s\033\\' (hostname) $PWD
end

# === OSC 133: Semantic prompt zones ===
function __tanku_semantic_preexec --on-event fish_preexec
    printf '\033]133;C;\007'
end
# D carries the exit status for "tanku cli get-text --last-command --json".
# fish_postexec does not fire for an empty command line.
function __tanku_semantic_postexec --on-event fish_postexec
    printf '\033]133;D;%s\007' $status
end
function __tanku_semantic_precmd --on-event fish_prompt
    # Recover input modes and the cursor abandoned by a crashed TUI or
    # disconnected SSH (#551).
    if test "$TERM_PROGRAM" = Tanku; or begin; test -n "$TMUX"; and test -n "$TANKU_SESSION"; end
        printf '\033[?1000;1002;1003;1004;1005;1006;1007;1016l\033[?25h'
    end
    printf '\033]133;A\007'
end

# === OSC 1337: User variables (AI fix hooks) ===
function __tanku_set_user_var
    # Only emit when inside a Tanku/WezTerm pane.
    # Guards return 1: a bare return inherits the guard's success status,
    # which made callers believe the var was emitted (#511).
    if test "$TERM" != kaku; and not set -q WEZTERM_PANE
        return 1
    end
    if set -q WEZTERM_SHELL_SKIP_USER_VARS; and test "$WEZTERM_SHELL_SKIP_USER_VARS" = 1
        return 1
    end
    if not command -q base64
        return 1
    end
    set -l encoded (printf '%s' $argv[2] | base64 | tr -d '\r\n')
    if set -q TMUX
        printf '\033Ptmux;\033\033]1337;SetUserVar=%s=%s\007\033\\' $argv[1] $encoded
    else
        printf '\033]1337;SetUserVar=%s=%s\007' $argv[1] $encoded
    end
end

# Authenticate Tanku's privileged control messages so arbitrary PTY output
# cannot trigger local AI requests or reuse the user's assistant credentials.
function __tanku_set_ai_user_var
    set -l capability_file "$HOME/.config/tanku/ai_inline_capability"
    test -r "$capability_file"; or return 1
    # read reports EOF as failure when the file lacks a trailing newline,
    # but still fills the variable; accept that case (#511).
    read -l capability < "$capability_file"; or test -n "$capability"; or return 1
    test -n "$capability"; or return 1
    __tanku_set_user_var $argv[1] "$capability:$argv[2]"
end

# Capture last command for AI suggestion (preexec fires before command runs)
function __tanku_ai_preexec --on-event fish_preexec
    if set -q TANKU_AUTO_DISABLE
        return
    end
    __tanku_set_ai_user_var tanku_last_cmd $argv[1]; or true
    set -g _tanku_ai_cmd_pending 1
end

# Capture exit code for AI suggestion (fish_prompt fires after command finishes)
function __tanku_ai_precmd --on-event fish_prompt
    set -l last_exit $status
    if set -q TANKU_AUTO_DISABLE
        set -g _tanku_ai_cmd_pending 0
        return
    end
    if not set -q _tanku_ai_cmd_pending; or test "$_tanku_ai_cmd_pending" != 1
        return
    end
    __tanku_set_ai_user_var tanku_last_exit_code $last_exit; or true
    set -g _tanku_ai_cmd_pending 0
end

# AI generate: intercept Enter on "# query" lines.
# fish_preexec does not fire for comment-only lines, so we bind \r to
# catch the commandline buffer before fish discards the comment.
set -g __tanku_ai_waiting 0
set -g __tanku_ai_waiting_ts 0

function __tanku_ai_query_execute
    if not set -q TANKU_AUTO_DISABLE
        set -l cmd (commandline)
        # Only intercept a single-line comment (no newline in buffer)
        if string match -qr '^#[^\n]*$' -- $cmd
            # Block repeat Enter while waiting, auto-reset after 30 seconds
            if test "$__tanku_ai_waiting" = 1
                set -l now (date +%s)
                if test (math "$now - $__tanku_ai_waiting_ts") -gt 30
                    set -g __tanku_ai_waiting 0
                else
                    return
                end
            end
            # Prefix variants:
            #   '#? ...'  -> force explain (skip command synthesis)
            #   '## ...'  -> request multiple command candidates as a list
            #   '# ...'   -> default (model classifies the intent)
            # NB: fish's `string match` defaults to glob; '?' is a single-char
            # wildcard there, so we use -r (regex) for the first-char checks.
            set -l mode auto
            set -l body (string sub -s 2 -- $cmd)
            if string match -qr '^\?' -- $body
                set mode explain
                set body (string sub -s 2 -- $body)
            else if string match -qr '^#' -- $body
                set mode candidates
                set body (string sub -s 2 -- $body)
            end
            set -l query (string trim -- $body)
            if test -n "$query"
                builtin history append -- $cmd
                # Only flag the waiting state once the request was actually
                # emitted, so a failed send never blocks Enter (#511).
                # Identical requests still need a fresh user-var change event.
                if __tanku_set_ai_user_var tanku_ai_query ""; and __tanku_set_ai_user_var tanku_ai_query "[mode:$mode] $query"
                    set -g __tanku_ai_waiting 1
                    set -g __tanku_ai_waiting_ts (date +%s)
                    # Clear the submitted comment immediately so generated commands
                    # cannot append after the stale "# query" buffer.
                    commandline -r ""
                    commandline -f repaint
                    return
                end
            end
        end
    end
    set -g __tanku_ai_waiting 0
    commandline -f execute
end
bind \r __tanku_ai_query_execute
bind \n __tanku_ai_query_execute

# === Common abbreviations ===
abbr -a ll 'ls -lhF'
abbr -a la 'ls -lAhF'
abbr -a l 'ls -CF'

# Grep colors are functions, not abbreviations: an abbr whose expansion
# starts with its own name re-expands each time a space is typed right
# after `grep`, duplicating `--color=auto` while editing the command.
function grep --wraps grep; command grep --color=auto $argv; end
function egrep --wraps grep; command grep -E --color=auto $argv; end
function fgrep --wraps grep; command grep -F --color=auto $argv; end

# Git abbreviations
# Only abbreviate 'g' to 'git' when 'g' is not already an installed command, function, or abbr.
if not type -q g; and not abbr -q g
    abbr -a g git
end
abbr -a ga 'git add'
abbr -a gaa 'git add --all'
abbr -a gb 'git branch'
abbr -a gbd 'git branch -d'
abbr -a gc 'git commit -v'
abbr -a gcmsg 'git commit -m'
abbr -a gco 'git checkout'
abbr -a gcb 'git checkout -b'
abbr -a gd 'git diff'
abbr -a gds 'git diff --staged'
abbr -a gf 'git fetch'
abbr -a gl 'git pull'
abbr -a gp 'git push'
abbr -a gst 'git status'
abbr -a gss 'git status -s'
abbr -a glo 'git log --oneline --decorate'
abbr -a glg 'git log --stat'

# Directory navigation
abbr -a md 'mkdir -p'
abbr -a ... 'cd ../..'
abbr -a .... 'cd ../../..'

# yazi launcher - cd into the directory yazi is in when you exit.
function y
    set -l yazi_cmd "$HOME/.config/tanku/fish/bin/yazi"
    if not test -x "$yazi_cmd"
        set yazi_cmd (command -v yazi 2>/dev/null; or true)
    end
    if test -z "$yazi_cmd"
        echo "yazi not found. Install it with: brew install yazi"
        return 127
    end
    set -l tmp (mktemp -t 'yazi-cwd.XXXXXX')
    $yazi_cmd $argv --cwd-file=$tmp
    if set -l cwd (command cat -- $tmp); and test -n "$cwd"; and test "$cwd" != "$PWD"
        builtin cd -- $cwd
    end
    rm -f -- $tmp
end

# k - AI chat CLI bundled with Tanku. Kaku's own `k` keeps the name.
if not functions -q k
function k
    set -l k_cmd ""
    for _candidate in "$HOME/.config/tanku/fish/bin/k" "$HOME/Applications/Tanku.app/Contents/MacOS/k" "/Applications/Tanku.app/Contents/MacOS/k"
        if test -x "$_candidate"
            set k_cmd "$_candidate"
            break
        end
    end
    if test -z "$k_cmd"
        echo "k: Tanku app not found. Install Tanku from https://github.com/enf-alan/Tanku"
        return 127
    end
    $k_cmd $argv
end
end
EOF

echo -e "  ${GREEN}✓${NC} ${BOLD}Script${NC}      Generated tanku.fish init script"

# 5. Install fish conf.d entry point
mkdir -p "$FISH_CONF_D_DIR"
cat <<EOF >"$FISH_CONF_D_FILE"
# Tanku shell integration -- managed. Remove with: tanku reset
set -l _tanku_fish_init "\$HOME/.config/tanku/fish/tanku.fish"
if test -f \$_tanku_fish_init
    source \$_tanku_fish_init
end
EOF

echo -e "  ${GREEN}✓${NC} ${BOLD}Integrate${NC}   Installed ${NC}~/.config/fish/conf.d/tanku.fish${NC}"

echo ""
echo -e "${GREEN}${BOLD}Tanku Fish setup complete!${NC}"
echo ""
echo "Restart fish or run: source ~/.config/fish/conf.d/tanku.fish"
echo "Roll back anytime with: tanku reset"
