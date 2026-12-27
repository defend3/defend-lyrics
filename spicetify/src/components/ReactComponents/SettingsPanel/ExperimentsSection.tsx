import type React from "react";
import {
  EXPERIMENT_CATEGORIES,
  getVisibleExperiments,
} from "../../../utils/experiments.ts";
import { ExperimentRow } from "./ExperimentsPanel.tsx";
import { ExperimentsIcon } from "./icons.tsx";
import type { SectionDef } from "./model.ts";

export const experimentsSection: SectionDef = {
  id: "experiments",
  title: "Experiments",
  icon: ExperimentsIcon,
  intro: "Features still being shaped. Turn one off if you prefer how things worked before.",
  emptyText: "No experiments right now.",
  // One group per category with anything in it, in EXPERIMENT_CATEGORIES order.
  groups: () => {
    const visible = getVisibleExperiments();
    return EXPERIMENT_CATEGORIES.map(({ id, title }) => ({
      title,
      settings: visible
        .filter((experiment) => experiment.category === id)
        .map((experiment) => ({
          id: `experiment:${experiment.id}`,
          label: experiment.label,
          description: experiment.description,
          keywords: `experiment ${title.toLowerCase()}`,
          render: (label: React.ReactNode) => (
            <ExperimentRow experiment={experiment} label={label} />
          ),
        })),
    })).filter((group) => group.settings.length > 0);
  },
};
