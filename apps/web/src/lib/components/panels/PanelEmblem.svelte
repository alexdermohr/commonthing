<script lang="ts">
  import { garnrolleIcon } from "$lib/ui/icons";
  import { assignXCoreSegments } from "$lib/map/weaveModel";
  import { weaveTopics, type WeaveEntity } from "$lib/map/weaveTheme";

  /**
   * The same sign the entry carries on the map, so panel and marker read as
   * one thing. Purely decorative: the heading beside it carries the name.
   */
  let {
    kind,
    tags = [],
    nodeKind = "",
    large = false,
  }: {
    kind: "node" | "garnrolle" | "center";
    tags?: string[];
    nodeKind?: string | undefined;
    large?: boolean;
  } = $props();

  const PATHS = {
    northwest: "M10 10 24 24",
    southeast: "M24 24 38 38",
    northeast: "M38 10 24 24",
    southwest: "M24 24 10 38",
  } as const;

  let arms = $derived.by(() => {
    if (kind === "garnrolle") return [];
    const entity = {
      type: kind === "center" ? "webgemeindezentrum" : "node",
      tags,
      kind: nodeKind,
    } as unknown as WeaveEntity;
    const segments = assignXCoreSegments(weaveTopics(entity));
    // Strand A lies below strand B, exactly as in the marker.
    return (["northwest", "southeast", "northeast", "southwest"] as const).map(
      (arm) => ({
        path: PATHS[arm],
        color: segments.find((segment) => segment.arm === arm)?.color,
      }),
    );
  });
</script>

{#if kind === "garnrolle"}
  <img class="emblem" src={garnrolleIcon} alt="" width="48" height="48" />
{:else}
  <svg
    class="emblem"
    class:large
    viewBox="0 0 48 48"
    width="48"
    height="48"
    fill="none"
    aria-hidden="true"
  >
    {#if kind === "center"}
      <circle cx="24" cy="24" r="23" fill="#d7b684" stroke="#664835" />
      <circle cx="24" cy="24" r="18.5" fill="#ead7b8" stroke="#7a5840" />
    {:else}
      <circle class="ground" cx="24" cy="24" r="24" />
    {/if}
    <g
      stroke-width="6"
      stroke-linecap="round"
      transform={kind === "center"
        ? "translate(24 24) scale(.62) translate(-24 -24)"
        : "translate(24 24) scale(.8) translate(-24 -24)"}
    >
      {#each arms as arm}<path d={arm.path} stroke={arm.color} />{/each}
      {#each arms as arm}<path
          d={arm.path}
          stroke="#fff"
          stroke-opacity=".4"
          stroke-width="1.4"
          stroke-linecap="butt"
          stroke-dasharray="2.2 2.6"
        />{/each}
    </g>
    {#if kind === "center"}
      <circle
        cx="24"
        cy="24"
        r="20.8"
        stroke="#64462f"
        stroke-width="1.2"
        stroke-dasharray="2.4 2"
      />
    {/if}
  </svg>
{/if}

<style>
  .emblem {
    display: block;
    flex: none;
    width: 48px;
    height: 48px;
    object-fit: contain;
  }
  .large {
    width: clamp(56px, 11vw, 112px);
    height: auto;
  }
  /* Light in both colour schemes, like the map the yarn colours come from. */
  .ground {
    fill: #e1e9e4;
  }
</style>
