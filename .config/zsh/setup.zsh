# Sourced by ~/.zshrc; dependencies are installed by the full desktop installer.
[[ -o interactive ]] || return 0

if [[ -r /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh ]]; then
    source /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh
fi
if [[ -r /usr/share/zsh/plugins/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh ]]; then
    source /usr/share/zsh/plugins/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh
fi

if [[ -n ${_arch_logo_fd-} ]]; then
    fastfetch -c "$HOME/.config/fastfetch/config-pokemon.jsonc" --logo-type file-raw --logo-height 10 --logo-width 5 --logo - <&$_arch_logo_fd
    exec {_arch_logo_fd}<&-
    unset _arch_logo_fd
fi
