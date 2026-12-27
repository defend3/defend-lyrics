import { useStore } from "@nanostores/react";
import type React from "react";
import {
  $experiment,
  type ExperimentId,
  type ResolvedExperiment,
  setExperiment,
} from "../../../utils/experiments.ts";
import { $backgroundStyle } from "../../../utils/stores.ts";
import { BACKGROUND_STYLE_LABELS } from "./BackgroundSection.tsx";
import { Row, Toggle } from "./components.tsx";

// Settings outside the experiment that keep it from taking effect. Each is a hook,
// called on every render of its own row; it returns the note to show, or false.
const CONFLICTS: Partial<Record<ExperimentId, () => string | false>> = {
  canvasImmersive: () => {
    const style = useStore($backgroundStyle);
    return (
      style !== "dynamic" &&
      `Not showing: Background is set to ${BACKGROUND_STYLE_LABELS[style] ?? style}. Switch it to Dynamic (Kawarp) to use this.`
    );
  },
};

const noConflict = () => false as const;

export function ExperimentRow({ experiment, label }: { experiment: ResolvedExperiment; label: React.ReactNode }) {
  const enabled = useStore($experiment(experiment.id));
  const conflict = (CONFLICTS[experiment.id] ?? noConflict)();
  return (
    <Row label={label} description={experiment.description} note={(enabled && conflict) || undefined}>
      <Toggle
        label={experiment.label}
        checked={enabled}
        onChange={(v) => setExperiment(experiment.id, v)}
        locked={experiment.forceState !== undefined}
      />
    </Row>
  );
}
