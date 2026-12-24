# Shell integration for zsh: marks where each command starts and how it ends, then steps aside.
# The terminal points ZDOTDIR here; the user's own folder is put back before anything of theirs is read.
if [[ -n $SHELL_INTEGRATION_ZDOTDIR ]]; then
  export ZDOTDIR=$SHELL_INTEGRATION_ZDOTDIR
else
  unset ZDOTDIR
fi
unset SHELL_INTEGRATION_ZDOTDIR
[[ -f ${ZDOTDIR:-$HOME}/.zshenv ]] && source ${ZDOTDIR:-$HOME}/.zshenv

# The marks carry a key only this shell knows, so that printed text cannot pass for one.
if [[ -o interactive && -n $SHELL_INTEGRATION_NONCE ]]; then
  typeset -g __si_nonce=$SHELL_INTEGRATION_NONCE __si_ran= __si_count=0
  # The app keeps the accounts in use in a file, one VARIABLE=folder per line. It is read before every command, so that a
  # terminal that was already open follows a change. An empty folder stands for the agent's own sign-in: the variable is then
  # removed, but only while it points into the app's folders, never a value of the user's own.
  __si_accounts() {
    [[ -n $SHELL_INTEGRATION_ACCOUNT_ROOT && -r $SHELL_INTEGRATION_ACCOUNTS ]] || return 0
    local name folder
    while IFS='=' read -r name folder; do
      [[ $name =~ '^[A-Za-z_][A-Za-z0-9_]*$' ]] || continue
      if [[ -n $folder ]]; then
        export "$name=$folder"
      elif [[ ${(P)name} == "$SHELL_INTEGRATION_ACCOUNT_ROOT"/* ]]; then
        unset $name
      fi
    done < $SHELL_INTEGRATION_ACCOUNTS
  }
  __si_preexec() {
    __si_accounts
    # The command line ends here: what the command prints is not marked as part of it.
    printf '\033]8;;\033\\'
    local text=${1//[[:cntrl:]]/ }
    __si_ran=1
    (( __si_count += 1 ))
    # A semicolon would split the sequence, so it travels as a private-use character.
    printf '\033]2;si:%s:C:%s\007' $__si_nonce ${text//;/$''}
  }
  __si_precmd() {
    local code=$?
    [[ -n $__si_ran ]] && printf '\033]2;si:%s:D:%s\007' $__si_nonce $code
    __si_ran=
    # A hyperlink on the prompt and the command typed at it, numbered like the command, marks where its block starts.
    printf '\033]8;;si:%s:%s\033\\' $__si_nonce $(( __si_count + 1 ))
  }
  autoload -Uz add-zsh-hook
  add-zsh-hook preexec __si_preexec
  add-zsh-hook precmd __si_precmd
fi
# Programs started from here must not see the key.
unset SHELL_INTEGRATION_NONCE
