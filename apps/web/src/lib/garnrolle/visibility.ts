import type { Account, GarnrolleMapState, Location } from "$lib/map/types";

export type { GarnrolleMapState } from "$lib/map/types";

/**
 * UI-facing visibility. Persistence-only `not_on_map` is projected as
 * `private`; missing account data remains a separate `unknown` state.
 */
export type GarnrolleVisibilityState =
  | "unknown"
  | "private"
  | "exact"
  | "radius";

export type GarnrolleVisibilityView = {
  state: GarnrolleVisibilityState;
  label: string;
  description: string;
  publicPos: Location | null;
  radiusM: number | null;
  canZoomToMap: boolean;
};

export function deriveGarnrolleMapState(
  account: Account | null | undefined,
): GarnrolleMapState {
  if (!account?.public_pos) return "not_on_map";
  if ((account.radius_m ?? 0) > 0) return "radius";
  return "exact";
}

export function describeGarnrolleVisibility(
  account: Account | null | undefined,
): GarnrolleVisibilityView {
  if (!account) {
    return {
      state: "unknown",
      label: "Nicht verfügbar",
      description:
        "Die öffentliche Sichtbarkeit deiner Garnrolle konnte noch nicht bestimmt werden.",
      publicPos: null,
      radiusM: null,
      canZoomToMap: false,
    };
  }

  const mapState = deriveGarnrolleMapState(account);
  if (mapState === "exact") {
    return {
      state: "exact",
      label: "Öffentlich exakt",
      description: "Deine Garnrolle steht genau am Kartenanker.",
      publicPos: account.public_pos ?? null,
      radiusM: 0,
      canZoomToMap: true,
    };
  }
  if (mapState === "radius") {
    const radiusM = account.radius_m ?? null;
    return {
      state: "radius",
      label: "Öffentlich ungefähr",
      description: radiusM
        ? `Deine Garnrolle wird öffentlich ungefähr im Umkreis von ${radiusM} m angezeigt.`
        : "Deine Garnrolle wird öffentlich ungefähr angezeigt.",
      publicPos: account.public_pos ?? null,
      radiusM,
      canZoomToMap: true,
    };
  }
  return {
    state: "private",
    label: "Privat",
    description:
      "Deine Garnrolle hat keine öffentliche Kartenposition. Ein privater Kartenanker kann trotzdem gespeichert sein.",
    publicPos: null,
    radiusM: null,
    canZoomToMap: false,
  };
}

export function findOwnGarnrolle(
  accounts: Account[],
  accountId: string | null | undefined,
): Account | null {
  if (!accountId) return null;
  return accounts.find((account) => account.id === accountId) ?? null;
}
