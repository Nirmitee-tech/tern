# Tern for Homebrew, with this repository as the tap:
#   brew tap nirmitee-tech/tern https://github.com/Nirmitee-tech/tern
#   brew install --cask nirmitee-tech/tern/tern
# The full name matters: Homebrew's own `tern` is an unrelated formula.
# It installs the latest release, the same zip as scripts/install.sh. Tern then updates itself, so the
# cask needs no change per release and `brew upgrade` leaves Tern alone.
cask "tern" do
  version :latest
  sha256 :no_check

  url "https://github.com/Nirmitee-tech/tern/releases/latest/download/Tern-macos.zip"
  name "Tern"
  desc "Terminal workspace for AI coding agents, with files, search, an editor and git"
  homepage "https://nirmitee-tech.github.io/tern/"

  auto_updates true
  depends_on macos: :ventura

  app "Tern.app"

  # Tern is signed ad hoc, not notarized, so macOS would refuse to open a quarantined copy. Homebrew
  # quarantines what it downloads; the install script's curl doesn't, and this matches it.
  postflight_steps do
    run "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "{{appdir}}/Tern.app"], must_succeed: false
  end

  zap trash: [
    "~/Library/Application Support/Tern",
    "~/Library/Preferences/dev.tern.terminal.plist",
    "~/Library/Saved Application State/dev.tern.terminal.savedState",
  ]
end
