import { describe, expect, it } from "vitest";
import type { MapEntityViewModel } from "$lib/map/types";
import { groupObjectChoices } from "./objectChoices";

const entry = (type: MapEntityViewModel["type"], title: string) =>
  ({ id: title, type, title }) as MapEntityViewModel;

const read = (groups: ReturnType<typeof groupObjectChoices>) =>
  groups.map(({ label, items }) => [label, ...items.map((item) => item.title)]);

describe("groupObjectChoices", () => {
  it("puts places before Garnrollen and sorts each kind A–Z", () => {
    expect(
      read(
        groupObjectChoices([
          entry("garnrolle", "nachbar 10"),
          entry("node", "Ölmühle"),
          entry("garnrolle", "Nachbar 2"),
          entry("webgemeindezentrum", "Park"),
          entry("node", "Obstwiese"),
          entry("node", "Pumpe"),
        ]),
      ),
    ).toEqual([
      ["Webgemeindezentrum", "Park"],
      ["Knoten", "Obstwiese", "Ölmühle", "Pumpe"],
      ["Garnrollen", "Nachbar 2", "nachbar 10"],
    ]);
  });

  it("separates the tapped stack from Garnrollen that only overlap it", () => {
    const spools = ["c", "a", "b"].map((title) => entry("garnrolle", title));
    expect(read(groupObjectChoices(spools, new Set(["c", "a"])))).toEqual([
      ["Garnrollen am selben Ort", "a", "c"],
      ["Garnrolle daneben", "b"],
    ]);
    expect(read(groupObjectChoices(spools, new Set(["a", "b", "c"])))).toEqual([
      ["Garnrollen", "a", "b", "c"],
    ]);
  });

  it("does not change the given list", () => {
    const objects = [entry("node", "b"), entry("node", "a")];
    groupObjectChoices(objects);
    expect(objects.map((object) => object.title)).toEqual(["b", "a"]);
  });
});
