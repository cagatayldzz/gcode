# Shell integration for bash: marks where each command starts and how it ends. It is loaded by the first prompt through
# PROMPT_COMMAND and works with the bash 3.2 that macOS ships.
__si_rest=${PROMPT_COMMAND#'. "$SHELL_INTEGRATION_SCRIPT"'}
__si_rest=${__si_rest#;}
export -n PROMPT_COMMAND
PROMPT_COMMAND=$__si_rest

# Without the key, or with a DEBUG trap of the user's own, nothing is changed.
if [[ -n $SHELL_INTEGRATION_NONCE && -z $(trap -p DEBUG) ]]; then
  __si_nonce=$SHELL_INTEGRATION_NONCE
  __si_ran=
  __si_ready=
  __si_count=0
  # bash 3.2 does not expand $'…' inside a replacement, so the character is kept in a variable.
  __si_semicolon=$'\xef\x80\xbb'
  __si_precmd() {
    local code=$?
    [[ -n $__si_ran ]] && printf '\033]2;si:%s:D:%s\007' "$__si_nonce" "$code"
    __si_ran=
    __si_ready=
    # A hyperlink on the prompt and the command typed at it, numbered like the command, marks where its block starts.
    printf '\033]8;;si:%s:%s\033\\' "$__si_nonce" "$((__si_count + 1))"
    return $code
  }
  __si_arm() {
    __si_ready=1
  }
  # The app keeps the accounts in use in a file, one VARIABLE=folder per line. It is read before every command, so that a
  # terminal that was already open follows a change. An empty folder stands for the agent's own sign-in: the variable is then
  # removed, but only while it points into the app's folders, never a value of the user's own.
  __si_accounts() {
    [[ -n $SHELL_INTEGRATION_ACCOUNT_ROOT && -r $SHELL_INTEGRATION_ACCOUNTS ]] || return 0
    local name folder pattern='^[A-Za-z_][A-Za-z0-9_]*$'
    while IFS='=' read -r name folder; do
      [[ $name =~ $pattern ]] || continue
      if [[ -n $folder ]]; then
        export "$name=$folder"
      elif [[ ${!name} == "$SHELL_INTEGRATION_ACCOUNT_ROOT"/* ]]; then
        unset "$name"
      fi
    done < "$SHELL_INTEGRATION_ACCOUNTS"
  }
  __si_preexec() {
    [[ -n $__si_ready && -z $COMP_LINE ]] || return 0
    case $BASH_COMMAND in __si_*) return 0 ;; esac
    __si_ready=
    __si_ran=1
    __si_count=$((__si_count + 1))
    # The command line ends here: what the command prints is not marked as part of it.
    printf '\033]8;;\033\\'
    __si_accounts
    local text
    text=$(HISTTIMEFORMAT= builtin history 1)
    text=${text#*[0-9][ *] }
    text=${text//[[:cntrl:]]/ }
    printf '\033]2;si:%s:C:%s\007' "$__si_nonce" "${text//;/$__si_semicolon}"
  }
  trap '__si_preexec' DEBUG
  PROMPT_COMMAND="__si_precmd${PROMPT_COMMAND:+; $PROMPT_COMMAND}; __si_arm"
fi
unset SHELL_INTEGRATION_NONCE SHELL_INTEGRATION_SCRIPT __si_rest
# The first prompt follows without another PROMPT_COMMAND, so its block is marked here.
[[ -n $__si_nonce ]] && printf '\033]8;;si:%s:1\033\\' "$__si_nonce"
# Last, so that nothing above is taken for a command the user typed. The first prompt is ready now.
__si_ready=${__si_nonce:+1}
