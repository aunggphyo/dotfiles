# Installed as ~/.zshrc; keep machine-specific settings in ~/.zshrc.local.
export ZSH="$HOME/.oh-my-zsh"
ZSH_THEME="robbyrussell"
plugins=(git)

HISTFILE="$HOME/.zsh_history"
HISTSIZE=10000
SAVEHIST=10000

if [[ -r "$ZSH/oh-my-zsh.sh" ]]; then
    source "$ZSH/oh-my-zsh.sh"
else
    autoload -Uz compinit
    compinit
    PROMPT='%n@%m %~ %# '
fi

[[ -r "$HOME/.zshrc.local" ]] && source "$HOME/.zshrc.local"
