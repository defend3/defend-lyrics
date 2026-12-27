import { GetExpireStore } from "../../../modules/Store";
import { CONFIG } from "../../../utils/config.ts";

// A getter so a pushed TTL applies to every write from then on.
const CacheStore = GetExpireStore("SpicyLyrics_ArtistVisuals", 3, {
  Unit: "Days",
  get Duration() {
    return CONFIG.cache.artistVisualsTtlDays;
  },
});
export default CacheStore;
