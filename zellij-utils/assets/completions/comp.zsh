function zr () { tessera run --name "$*" -- zsh -ic "$*";}
function zrf () { tessera run --name "$*" --floating -- zsh -ic "$*";}
function zri () { tessera run --name "$*" --in-place -- zsh -ic "$*";}
function ze () { tessera edit "$*";}
function zef () { tessera edit --floating "$*";}
function zei () { tessera edit --in-place "$*";}
function zpipe () { 
  if [ -z "$1" ]; then
    tessera pipe;
  else 
    tessera pipe -p $1;
  fi
}