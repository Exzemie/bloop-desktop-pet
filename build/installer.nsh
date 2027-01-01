; The Rust pet runs from the folder that is about to be replaced, so it has to leave first. Asked nicely, then not.
!macro closePet
  nsExec::Exec `"$SYSDIR\cmd.exe" /c taskkill /im bloop-pet.exe /fi "USERNAME eq %USERNAME%"`
  Sleep 500
  nsExec::Exec `"$SYSDIR\cmd.exe" /c taskkill /f /im bloop-pet.exe /fi "USERNAME eq %USERNAME%"`
!macroend
!macro customInit
  !insertmacro closePet
!macroend
!macro customUnInit
  !insertmacro closePet
!macroend
