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
  typeset -g __si_nonce=$SHELL_INTEGRATION_NONCE __si_ran=
  __si_preexec() {
    local text=${1//[[:cntrl:]]/ }
    __si_ran=1
    # A semicolon would split the sequence, so it travels as a private-use character.
    printf '\033]2;si:%s:C:%s\007' $__si_nonce ${text//;/$''}
  }
  __si_precmd() {
    local code=$?
    [[ -n $__si_ran ]] && printf '\033]2;si:%s:D:%s\007' $__si_nonce $code
    __si_ran=
  }
  autoload -Uz add-zsh-hook
  add-zsh-hook preexec __si_preexec
  add-zsh-hook precmd __si_precmd
fi
# Programs started from here must not see the key.
unset SHELL_INTEGRATION_NONCE
