#!/usr/bin/env bash
# Where the Starship prompt and Smart Tab start (#503):
#   inside Tanku                 -> both
#   tmux started from Tanku      -> both (TANKU_SESSION inherited)
#   another terminal            -> neither
#   another terminal + opt-in   -> prompt only
#   leaked marker, no tmux      -> neither, marker dropped
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../../.." && pwd)"
source "$SCRIPT_DIR/common.sh"

tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/tanku-prompt-scope.XXXXXX")"
cleanup() { rm -rf "$tmp_dir"; }
trap cleanup EXIT

fail() { echo "prompt_scope: $*" >&2; exit 1; }

# A starship stub whose `init zsh` output marks that it ran.
mkdir -p "$tmp_dir/bin"
cat >"$tmp_dir/bin/starship" <<'STUB'
#!/usr/bin/env bash
case "${1:-}" in
  init) echo 'typeset -g __TANKU_STARSHIP_RAN=1' ;;
  *) exit 1 ;;
esac
STUB
chmod +x "$tmp_dir/bin/starship"

HOME="$tmp_dir/home"
ZDOTDIR="$HOME"
mkdir -p "$HOME"
vendor_dir="$tmp_dir/vendor"
create_stub_vendor_dir "$vendor_dir"
mkdir -p "$vendor_dir/zsh-syntax-highlighting"

PATH="$tmp_dir/bin:$PATH" HOME="$HOME" ZDOTDIR="$ZDOTDIR" \
  TANKU_INIT_INTERNAL=1 TANKU_SKIP_TOOL_BOOTSTRAP=1 TANKU_SKIP_TERMINFO_BOOTSTRAP=1 \
  TANKU_VENDOR_DIR="$vendor_dir" \
  bash "$REPO_ROOT/assets/shell-integration/setup_zsh.sh" --update-only >/dev/null 2>&1 \
  || fail "setup_zsh.sh --update-only failed"
[[ -f "$HOME/.config/tanku/zsh/tanku.zsh" ]] || fail "tanku.zsh was not generated"

# probe <label> <expected "ran tab marker"> [ENV=VAL ...]
probe() {
  local label="$1" expected="$2"; shift 2
  local out
  out="$(env -i PATH="$tmp_dir/bin:/usr/bin:/bin" HOME="$HOME" ZDOTDIR="$ZDOTDIR" TERM=xterm-256color "$@" \
    zsh -f -c '
source "$HOME/.config/tanku/zsh/tanku.zsh"
print -r -- "${__TANKU_STARSHIP_RAN:-0} ${+functions[_tanku_tab_widget]} ${TANKU_SESSION:-_}"
' 2>&1 | tail -n 1)" || fail "$label: zsh exited non-zero: $out"
  [[ "$out" == "$expected" ]] || fail "$label: expected [$expected] got [$out]"
  echo "prompt_scope: $label ok ($out)" >&2
}

probe "inside Tanku"                 "1 1 1" TERM_PROGRAM=Tanku
probe "tmux started from Tanku"      "1 1 1" TERM_PROGRAM=tmux TMUX=/tmp/tmux-0/default,1,0 TANKU_SESSION=1
probe "tmux started elsewhere"      "0 0 _" TERM_PROGRAM=tmux TMUX=/tmp/tmux-0/default,1,0
probe "other terminal"              "0 0 _" TERM_PROGRAM=vscode
probe "other terminal, opt-in"      "1 0 _" TERM_PROGRAM=vscode TANKU_PROMPT_EVERYWHERE=1
probe "leaked marker, no tmux"      "0 0 _" TERM_PROGRAM=vscode TANKU_SESSION=1

# Powerlevel10k marks its own prompts inside Tanku, so a resize does not
# reflow the instant prompt; a value the user set is kept.
p10k() {
  local label="$1" expected="$2"; shift 2
  local out
  out="$(env -i PATH="$tmp_dir/bin:/usr/bin:/bin" HOME="$HOME" ZDOTDIR="$ZDOTDIR" TERM=xterm-256color "$@" \
    zsh -f -c '
[[ -n "${P10K_PRESET:-}" ]] && typeset -g POWERLEVEL9K_TERM_SHELL_INTEGRATION="$P10K_PRESET"
source "$HOME/.config/tanku/zsh/tanku.zsh"
print -r -- "${POWERLEVEL9K_TERM_SHELL_INTEGRATION:-unset}"
' 2>&1 | tail -n 1)" || fail "$label: zsh exited non-zero: $out"
  [[ "$out" == "$expected" ]] || fail "$label: expected [$expected] got [$out]"
  echo "prompt_scope: $label ok ($out)" >&2
}
p10k "p10k marks inside Tanku"       "true"  TERM_PROGRAM=Tanku
p10k "p10k user value kept"         "false" TERM_PROGRAM=Tanku P10K_PRESET=false
p10k "p10k untouched elsewhere"     "unset" TERM_PROGRAM=vscode

echo "prompt_scope: all cases passed" >&2
