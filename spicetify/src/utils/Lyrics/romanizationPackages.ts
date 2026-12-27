// Large romanization libraries, downloaded the first time a song needs them.
// Both are plain scripts that set a global when they run.
const Cdn = "https://cdn.jsdelivr.net/npm";
const KuromojiUrl = `${Cdn}/@sglkc/kuromoji@1.1.0`;

export const KuromojiDictionaryUrl = `${KuromojiUrl}/dict/`;

export const LoadKuromoji = async (): Promise<any> => {
  await import(`${KuromojiUrl}/build/kuromoji.js`);
  return (globalThis as any).kuromoji;
};

export const LoadPinyin = async (): Promise<any> => {
  await import(`${Cdn}/pinyin-pro@3.29.5/dist/index.js`);
  return (globalThis as any).pinyinPro;
};
