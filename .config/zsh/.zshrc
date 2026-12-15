# Start the logo generator while Oh My Zsh loads. Fastfetch still writes
# directly to this terminal before the first prompt.
if [[ -o interactive && -t 1 && ${TERM:-dumb} != dumb && ${DOTFILES_POKEMON:-1} != 0 ]] &&
    (( $+commands[pokemon-colorscripts] )); then
    exec {_arch_logo_fd}< <(exec pokemon-colorscripts --no-title -s -r)
fi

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

# NVM's normal auto-use resolves even exact installed versions through many
# subprocesses. Use the local version directly only for unambiguous installs.
# Read aliases each time so nvm alias default takes effect in the next shell.
export NVM_DIR="$HOME/.config/nvm"
_arch_nvm_version() {
    setopt localoptions extendedglob
    local version node_path=${commands[node]-}
    [[ -z ${PREFIX-}${NPM_CONFIG_USERCONFIG-}${npm_config_userconfig-} &&
       ! -e ~/.npmrc && ${NVM_SYMLINK_CURRENT-} != true &&
       -z ${(M)${(k)parameters}:#(#i)npm_config_prefix} ]] || return 1
    local directory=$PWD
    while [[ $directory != / ]]; do
        [[ ! -e $directory/.npmrc ]] || return 1
        directory=${directory:h}
    done
    if [[ $node_path == "$NVM_DIR"/versions/node/*/bin/node ]]; then
        version=${node_path:h:h:t}
    elif [[ -r $NVM_DIR/alias/default && $PATH != *"$NVM_DIR/"* ]]; then
        version=$(<"$NVM_DIR/alias/default")
        if [[ $version == 'lts/*' && -r "$NVM_DIR/alias/lts/*" ]]; then
            version=$(<"$NVM_DIR/alias/lts/*")
        fi
        if [[ $version == lts/[a-zA-Z]## && -r "$NVM_DIR/alias/$version" ]]; then
            version=$(<"$NVM_DIR/alias/$version")
        fi
    fi
    [[ $version == v<->.<->.<-> && -x "$NVM_DIR/versions/node/$version/bin/node" ]] || return 1
    local root="$NVM_DIR/versions/node/$version"
    [[ ! -e $root/etc/npmrc && ! -e $root/lib/node_modules/npm/npmrc ]] || return 1
    export NVM_BIN="$root/bin" NVM_INC="$root/include/node"
}
if [[ -s "$NVM_DIR/nvm.sh" && ! "$NVM_DIR/nvm.sh" -ef /usr/share/nvm/nvm.sh ]]; then
    if _arch_nvm_version; then
        [[ ${commands[node]-} == "$NVM_BIN/node" ]] || export PATH="$NVM_BIN:$PATH"
        . "$NVM_DIR/nvm.sh" --no-use
        if (( $+commands[manpath] )); then
            export MANPATH="$(nvm_change_path "${MANPATH-}" /share/man "${NVM_BIN:h}")"
            [[ $MANPATH == :* || $MANPATH == *::* || $MANPATH == *: ]] || MANPATH+=:
        fi
    else
        . "$NVM_DIR/nvm.sh"
    fi
    [[ -s "$NVM_DIR/bash_completion" ]] && . "$NVM_DIR/bash_completion"
elif [[ -r /usr/share/nvm/init-nvm.sh ]]; then
    . /usr/share/nvm/init-nvm.sh
fi
unfunction _arch_nvm_version

# Laravel CLI
. "$HOME/.config/laravel-cli/env.sh"

# Interactive extras: load autosuggestions, syntax highlighting, and Pokémon Fastfetch.
# Load these last so syntax highlighting can see widgets registered above.
source "$HOME/.config/zsh/setup.zsh"

# Prompt: initialize Starship after Oh My Zsh so it controls the prompt.
eval "$(starship init zsh)"
