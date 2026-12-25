function zr () { tessera run --name "$*" -- bash -ic "$*";}
function zrf () { tessera run --name "$*" --floating -- bash -ic "$*";}
function zri () { tessera run --name "$*" --in-place -- bash -ic "$*";}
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