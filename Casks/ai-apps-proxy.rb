cask "ai-apps-proxy" do
  version "0.0.4"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/Mauladen/ai-apps-proxy/releases/download/v#{version}/AIAppsProxy_#{version}_aarch64.dmg"
  name "AIAppsProxy"
  desc "Локальный релей: программы и терминалы идут через сохранённый HTTP-прокси"
  homepage "https://github.com/Mauladen/ai-apps-proxy"

  depends_on arch: :arm64
  depends_on macos: :monterey

  app "AIAppsProxy.app"

  postflight_steps do
    run "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "{{appdir}}/AIAppsProxy.app"]
  end

  uninstall launchctl: [
                "local.ai-apps-proxy.relay",
                "local.ai-apps-proxy.app",
              ],
            quit:      "local.ai-apps-proxy"

  zap script: {
        executable: "AIAppsProxy.app/Contents/MacOS/ai-apps-proxy",
        args:       ["cleanup"],
      },
      trash: [
        "~/Library/Application Support/AIAppsProxy",
        "~/Library/Application Support/local.ai-apps-proxy",
        "~/Library/Caches/local.ai-apps-proxy",
        "~/Library/HTTPStorages/local.ai-apps-proxy",
        "~/Library/LaunchAgents/local.ai-apps-proxy.app.plist",
        "~/Library/LaunchAgents/local.ai-apps-proxy.relay.plist",
        "~/Library/Preferences/local.ai-apps-proxy.plist",
        "~/Library/Saved Application State/local.ai-apps-proxy.savedState",
        "~/Library/WebKit/local.ai-apps-proxy",
        "~/.ai-apps-proxy-agy",
        "~/.ai-apps-proxy-agy-backups",
        "~/.ai-apps-proxy-codex",
        "~/.ai-apps-proxy-codex-backups",
        "~/.claude/proxy-backups",
        "~/.config/fish/conf.d/ai-apps-proxy-agy.fish",
        "~/.config/fish/conf.d/ai-apps-proxy-codex.fish",
      ]

  caveats <<~EOS
    Полное удаление вместе с системными настройками и данными:
      brew uninstall --zap --cask ai-apps-proxy
  EOS
end
