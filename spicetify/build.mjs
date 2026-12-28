// Bundles everything into one file, dist/lyrisle.js, for Spicetify's Extensions folder.
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { build } from "esbuild";
import * as sass from "sass";

const { version } = JSON.parse(await readFile("package.json", "utf8"));

// React comes from Spotify itself, through Spicetify.
const globals = {
  react: "Spicetify.React",
  "react-dom": "Spicetify.ReactDOM",
  "react-dom/client": "Spicetify.ReactDOM",
  "react/jsx-runtime": "Spicetify.ReactJSX",
};

const { outputFiles } = await build({
  entryPoints: ["src/app.tsx"],
  outdir: "dist",
  bundle: true,
  write: false,
  minify: true,
  format: "iife",
  jsx: "automatic",
  target: "chrome120",
  legalComments: "inline",
  plugins: [
    {
      name: "spicetify-globals",
      setup(b) {
        b.onResolve({ filter: /^react(-dom)?(\/(client|jsx-runtime))?$/ }, ({ path }) => ({ path, namespace: "spicetify" }));
        b.onLoad({ filter: /.*/, namespace: "spicetify" }, ({ path }) => ({ contents: `module.exports = ${globals[path]};` }));
      },
    },
    {
      name: "scss",
      setup(b) {
        b.onLoad({ filter: /\.scss$/ }, ({ path }) => ({ contents: sass.compile(path).css, loader: "css" }));
      },
    },
  ],
});
const text = (ext) => outputFiles.find((f) => f.path.endsWith(ext)).text;

await mkdir("dist", { recursive: true });
await writeFile(
  "dist/lyrisle.js",
  `// NAME: lyrisle
// VERSION: ${version}
// DESCRIPTION: Minimal word-by-word lyrics for Spotify.
// SPDX-License-Identifier: AGPL-3.0-or-later
// Modified December 2026 from Spicy Lyrics (github.com/Spikerko/spicy-lyrics) and
// Word Sync for Spicy Lyrics (github.com/a5phalt/spicy-lyrics-word-sync).
(async () => {
  // The old name, so it and an old defend.js don't both run
  if (window.__defend) return;
  window.__defend = true;
  const S = () => window.Spicetify;
  while (!(S()?.React && S().ReactJSX && S().ReactDOM && S().Platform && S().Player && S().LocalStorage && document.body)) {
    await new Promise((r) => setTimeout(r, 50));
  }
  const style = document.createElement("style");
  style.id = "defend-styles";
  style.textContent = ${JSON.stringify(text(".css"))};
  document.head.append(style);
${text(".js")}
})();
`
);
console.log(`dist/lyrisle.js ${(((await readFile("dist/lyrisle.js")).length) / 1024).toFixed(0)} KB`);
