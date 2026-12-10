# Artwork and trademarks

The LidRelay launch icon is drawn from vector paths in [Icon/generate.swift](Icon/generate.swift). Rebuild the icon with `bash Icon/build.sh`. The source and generated icon are covered by the repository MIT license.

The source archive and generic app ZIPs contain no provider logo files. Only when you choose LIDRELAY_MARKS=1, the local installation step retrieves the three service favicons from their owners' HTTPS endpoints in Icon/providers.py. It extracts only a known path and checks the SHA-256 of the complete monochrome SVG before saving it to the user's Application Support directory. The application uses macOS template rendering. No provider artwork is fetched when the app runs. The default build skips retrieval and falls back to system symbols on a clean Mac. Only opt in if you have the appropriate rights. The in-app logo switch selects system symbols. Review the providers' terms before distributing any artwork or branded screenshots.

Claude, Codex and Antigravity identify compatible applications. Their trademarks and artwork belong to their respective owners. The project is independent of Anthropic, OpenAI, Google and Apple. The repository license grants no trademark rights. Use the generic display setting for public screenshots. Review the relevant owner's terms before adding any new brand assets.

[Anthropic](https://www.anthropic.com/legal/trademark-guidelines) · [OpenAI](https://openai.com/brand/) · [Google](https://about.google/brand-resource-center/guidance/) · [Apple](https://developer.apple.com/design/human-interface-guidelines/sf-symbols/)
