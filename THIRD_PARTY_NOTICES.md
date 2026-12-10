# Third-party notices

The MIT license in the repository root covers LidRelay contributions. Bundled components retain the terms in [Resources/Answer/licenses](Resources/Answer/licenses). The app includes that directory in Contents/Resources/Answer. Keep those files and the source headers with copies.

| Component | Version or package | Terms |
| --- | --- | --- |
| [Marked](https://github.com/markedjs/marked) | 18.4.1 | MIT, with Markdown notices |
| [DOMPurify](https://github.com/cure53/DOMPurify) | 3.5.1 | Apache-2.0 OR MPL-2.0 |
| [KaTeX and fonts](https://github.com/KaTeX/KaTeX) | 0.19.1 | MIT |
| [highlight.js](https://github.com/highlightjs/cdn-release) | 11.12.0 | BSD-3-Clause |
| [Chart.js](https://github.com/chartjs/Chart.js) | 4.6.3 | MIT |
| [Mermaid](https://github.com/mermaid-js/mermaid) | 12.4.1 | MIT, with third-party components |
| [Nanum Gothic](https://github.com/google/fonts/tree/main/ofl/nanumgothic) | Regular, Bold | [SIL OFL 1.1](doc-fonts/OFL.txt), reserved names apply |

Mermaid is shipped as the unchanged upstream browser bundle. It includes third-party code under separate terms. The ELK layout component is available under [EPL-2.0](Resources/Answer/licenses/elkjs-LICENSE.md.txt). Obtain the corresponding elkjs 0.12.2 source, build scripts and instructions from [the package revision](https://github.com/kieler/elkjs/tree/4ef2a1def157aab8a5ba6ae0807f888c982f8f7d), the [published source package](https://registry.npmjs.org/elkjs/-/elkjs-0.12.2.tgz) and [Eclipse Layout Kernel](https://github.com/eclipse/elk). The source is available under the applicable upstream licenses. The notices directory also includes dependency notices from the renderer build toolchain.

Nanum Gothic files are installed together with their license on the execution host. The Python dependencies in requirements.txt are installed separately from their upstream packages. The official AI CLIs, GitHub CLI, tmux, Node.js, Apple SDKs and user account material are external to the source distribution. Each service has its own terms.
