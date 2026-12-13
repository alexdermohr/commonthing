import { get } from "svelte/store";
import { authStore } from "$lib/auth/store";
import { exitGuestAccount, requestGuestExitStepUp } from "$lib/api/guestExit";

type GuestExitOutcome =
  | { status: "cancelled" | "exited" }
  | { status: "blocked"; error: string }
  | { status: "step-up"; notice: string };

/** Optional UI command, loaded only when a guest explicitly requests exit. */
export async function confirmGuestExit(
  accountId: string,
  onConfirmed: () => void,
): Promise<GuestExitOutcome> {
  const matches = () => {
    const auth = get(authStore);
    return (
      auth.state === "authenticated" &&
      auth.authenticated &&
      auth.role === "gast" &&
      auth.account_id === accountId
    );
  };
  const changed = {
    status: "blocked",
    error:
      "Das angemeldete Konto hat sich geändert. Bitte prüfe deine Anmeldung.",
  } as const;

  // A delayed module load must not retarget even the confirmation dialog.
  if (!matches()) return changed;
  const confirmed = window.confirm(
    "Gastkonto wirklich vollständig auflösen? Nach diesem Schritt senden wir einen Bestätigungslink an deine hinterlegte E-Mail-Adresse. Erst dessen Bestätigung löscht Account, eigene Weberanträge, Passkeys und Sitzungen dauerhaft.",
  );
  if (!confirmed) return { status: "cancelled" };
  if (!matches()) return changed;
  onConfirmed();
  const result = await exitGuestAccount();
  if (result.status === "exited") return result;
  if (!matches()) return changed;
  await requestGuestExitStepUp(result.challengeId);
  return {
    status: "step-up",
    notice:
      "Bestätigungslink gesendet. Dein Gastkonto bleibt bestehen, bis du den Link in deiner E-Mail bestätigst.",
  };
}
