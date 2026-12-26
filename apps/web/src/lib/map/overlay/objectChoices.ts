import type { MapEntityViewModel } from "$lib/map/types";

export type ObjectChoiceGroup = {
  label: string;
  items: MapEntityViewModel[];
};

const collator = new Intl.Collator("de", {
  numeric: true,
  sensitivity: "base",
});

/**
 * Order of the on-demand map chooser: one group per kind, A–Z inside it.
 * Places come before Garnrollen, so a large house community never pushes the
 * few places at the same spot onto a later page.
 *
 * `stackIds` are the members of the tapped, still closed stack. When other
 * Garnrollen merely overlap it on screen, they get a group of their own, so
 * that the rows add up to the number shown on the stack.
 */
export function groupObjectChoices(
  objects: readonly MapEntityViewModel[],
  stackIds: ReadonlySet<string> = new Set(),
): ObjectChoiceGroup[] {
  const ofType = (type: MapEntityViewModel["type"]) =>
    objects
      .filter((object) => object.type === type)
      .sort((a, b) => collator.compare(a.title, b.title));
  const centers = ofType("webgemeindezentrum");
  const spools = ofType("garnrolle");
  const stacked = spools.filter((spool) => stackIds.has(spool.id));
  const beside = spools.filter((spool) => !stackIds.has(spool.id));
  const spoolGroups: ObjectChoiceGroup[] =
    stacked.length > 1 && beside.length > 0
      ? [
          { label: "Garnrollen am selben Ort", items: stacked },
          {
            label:
              beside.length === 1 ? "Garnrolle daneben" : "Garnrollen daneben",
            items: beside,
          },
        ]
      : [
          {
            label: spools.length === 1 ? "Garnrolle" : "Garnrollen",
            items: spools,
          },
        ];

  return [
    {
      label: centers.length === 1 ? "Webgemeindezentrum" : "Webgemeindezentren",
      items: centers,
    },
    { label: "Knoten", items: ofType("node") },
    ...spoolGroups,
  ].filter((group) => group.items.length > 0);
}
