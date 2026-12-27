// Pairs that aren't read as their two letters. An accent on the first letter or a
// diaeresis on the second splits a pair.
const PAIRS: Record<string, string> = {
  ου: "ou", αυ: "au", ευ: "eu", ηυ: "ēu", υι: "ui", γγ: "ng", γκ: "gk", γξ: "nx", γχ: "nch",
};
const LETTERS: Record<string, string> = {
  α: "a", β: "b", γ: "g", δ: "d", ε: "e", ζ: "z", η: "ē", θ: "th", ι: "i", κ: "k", λ: "l", μ: "m",
  ν: "n", ξ: "x", ο: "o", π: "p", ρ: "r", σ: "s", ς: "s", τ: "t", υ: "y", φ: "ph", χ: "ch", ψ: "ps", ω: "ō",
};

const Pair = new RegExp(`(${Object.keys(PAIRS).join("|")})(?!\\u0308)|\\p{Script=Greek}`, "giu");

/** Greek in Latin letters, with η and ω kept apart as ē and ō. Anything else stays as written. */
export const RomanizeGreek = (text: string): string =>
  text
    .normalize("NFD")
    .replace(/(?:\p{Script=Greek}\p{M}*)+/gu, (word) =>
      word
        .replace(Pair, (match) => {
          const latin = PAIRS[match.toLowerCase()] ?? LETTERS[match.toLowerCase()] ?? match;
          if (match === match.toLowerCase()) return latin;
          return match.length === 1 || match === match.toUpperCase() ? latin.toUpperCase() : latin[0].toUpperCase() + latin.slice(1);
        })
        // The macron over ē and ō is part of the letter; the Greek accents go.
        .replace(/[\u0300\u0301\u0308\u0313\u0314\u0342\u0345]/g, "")
    )
    .normalize("NFC");
