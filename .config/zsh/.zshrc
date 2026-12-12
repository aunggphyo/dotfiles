# Oh My Zsh: set the theme and plugins before loading the framework.
# Starship takes over the prompt later in this file.
export ZSH="$HOME/.oh-my-zsh"

ZSH_THEME="agnosterzak"

# git adds Git shortcuts; archlinux adds package-management shortcuts.
# https://github.com/ohmyzsh/ohmyzsh/tree/master/plugins/archlinux
plugins=(
    git
    archlinux
)

source "$ZSH/oh-my-zsh.sh"

# History: override Oh My Zsh defaults and append rather than replace saved history.
HISTFILE=~/.zsh_history
HISTSIZE=10000  # In-memory entries.
SAVEHIST=10000  # Entries saved to disk.
setopt appendhistory

# File listings: use lsd for icons, with shortcuts for long, hidden, and tree views.
alias ls='lsd'
alias l='ls -l'
alias la='ls -a'
alias lla='ls -la'
alias lt='ls --tree'
alias cl='clear'

# fzf: load fuzzy completions and key bindings, including Ctrl+R for history.
source <(fzf --zsh)

# Executable search path: user-installed tools take precedence over Bun and system tools.
export BUN_INSTALL="$HOME/.bun"
export PATH="$BUN_INSTALL/bin:$PATH"

# Make the installed Arch toolkit available from every directory.
export PATH="$HOME/.local/bin:$PATH"

# Bun: load tab completion if installed. The installer expands @@DOTFILES_HOME@@.
[ -s "@@DOTFILES_HOME@@/.bun/_bun" ] && source "@@DOTFILES_HOME@@/.bun/_bun"

# Node.js: load a standalone NVM install and its completions if present.
# Otherwise, use Arch's init script if available (including for a symlink to system NVM).
export NVM_DIR="$HOME/.config/nvm"
if [ -s "$NVM_DIR/nvm.sh" ] && ! [ "$NVM_DIR/nvm.sh" -ef /usr/share/nvm/nvm.sh ]; then
    . "$NVM_DIR/nvm.sh"
    [ -s "$NVM_DIR/bash_completion" ] && . "$NVM_DIR/bash_completion"
elif [ -r /usr/share/nvm/init-nvm.sh ]; then
    . /usr/share/nvm/init-nvm.sh
fi

# Interactive extras: load autosuggestions, syntax highlighting, and Pokémon Fastfetch.
# Load these last so syntax highlighting can see widgets registered above.
source "$HOME/.config/zsh/setup.zsh"

# Prompt: initialize Starship after Oh My Zsh so it controls the prompt.
eval "$(starship init zsh)"
