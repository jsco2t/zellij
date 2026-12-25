function __fish_tessera_complete_sessions
    tessera list-sessions --short --no-formatting 2>/dev/null
end
complete -c tessera -n "__fish_seen_subcommand_from attach" -f -a "(__fish_tessera_complete_sessions)" -d Session
complete -c tessera -n "__fish_seen_subcommand_from a" -f -a "(__fish_tessera_complete_sessions)" -d Session
complete -c tessera -n "__fish_seen_subcommand_from kill-session" -f -a "(__fish_tessera_complete_sessions)" -d Session
complete -c tessera -n "__fish_seen_subcommand_from k" -f -a "(__fish_tessera_complete_sessions)" -d Session
complete -c tessera -n "__fish_seen_subcommand_from delete-session" -f -a "(__fish_tessera_complete_sessions)" -d Session
complete -c tessera -n "__fish_seen_subcommand_from d" -f -a "(__fish_tessera_complete_sessions)" -d Session
complete -c tessera -n "__fish_seen_subcommand_from setup" -l generate-completion -x -a "bash elvish fish zsh powershell" -d Shell
function zr
  command tessera run --name "$argv" -- fish -c "$argv"
end
function zrf
  command tessera run --name "$argv" --floating -- fish -c "$argv"
end
function zri
  command tessera run --name "$argv" --in-place -- fish -c "$argv"
end
function ze
  command tessera edit $argv
end
function zef
  command tessera edit --floating $argv
end
function zei
  command tessera edit --in-place $argv
end

# the zpipe alias and its completions
function __fish_tessera_complete_aliases
  tessera list-aliases 2>/dev/null
end
function zpipe
  if count $argv > /dev/null
    command tessera pipe -p $argv
  else
    command tessera pipe
  end
end
complete -c zpipe -f -a "(__fish_tessera_complete_aliases)" -d Zpipes
