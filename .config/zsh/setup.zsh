# Sourced by ~/.zshrc; dependencies are installed by the full desktop installer.
[[ -o interactive ]] || return 0

if [[ -r /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh ]]; then
    source /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh
fi
if [[ -r /usr/share/zsh/plugins/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh ]]; then
    source /usr/share/zsh/plugins/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh
fi

# Keep redirected output clean; set DOTFILES_POKEMON=0 in ~/.zshrc.local to disable.
if [[ -t 1 && ${TERM:-dumb} != dumb && ${DOTFILES_POKEMON:-1} != 0 ]] \
    && (( $+commands[pokemon-colorscripts] )); then
    pokemon-colorscripts --random --no-title
fi
