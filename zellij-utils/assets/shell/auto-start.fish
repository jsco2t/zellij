# The following snippet is meant to be used like this in your fish config:
#
# if status is-interactive
#     # Configure auto-attach/exit to your likings (default is off).
#     # set ZELLIJ_AUTO_ATTACH true
#     # set ZELLIJ_AUTO_EXIT true
#     eval (tessera setup --generate-auto-start fish | string collect)
# end
# Only in interactive shells with a terminal.
if not set -q ZELLIJ; and status is-interactive; and isatty stdin
    if test "$ZELLIJ_AUTO_ATTACH" = "true"
        tessera attach -c
    else
        tessera
    end

    if test "$ZELLIJ_AUTO_EXIT" = "true"
        kill $fish_pid
    end
end
