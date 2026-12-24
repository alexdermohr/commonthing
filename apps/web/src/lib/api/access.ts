import { isRecord } from "$lib/utils/guards";

/** An access without a browser, as the device list reports it. */
export interface Access {
  device_id: string;
  name: string;
  last_active: string;
  expires_at: string;
}

/** What confirming a new access returns. The token is shown only this once. */
export interface NewAccess {
  name: string;
  expires_at: string;
  token: string;
}

export function readAccess(device: unknown): Access | null {
  if (!isRecord(device) || !isRecord(device.access)) return null;
  const { device_id, last_active, access } = device;
  return typeof device_id === "string" &&
    typeof last_active === "string" &&
    typeof access.name === "string" &&
    typeof access.expires_at === "string"
    ? {
        device_id,
        last_active,
        name: access.name,
        expires_at: access.expires_at,
      }
    : null;
}

export function readNewAccess(answer: unknown): NewAccess | null {
  if (!isRecord(answer) || !isRecord(answer.access)) return null;
  const { token, access } = answer;
  return typeof token === "string" &&
    typeof access.name === "string" &&
    typeof access.expires_at === "string"
    ? { token, name: access.name, expires_at: access.expires_at }
    : null;
}

async function send(
  path: string,
  method: string,
  body?: unknown,
): Promise<{ response: Response; answer: Record<string, unknown> }> {
  const response = await fetch(`/api/auth/${path}`, {
    method,
    credentials: "include",
    ...(body
      ? {
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body),
        }
      : {}),
  });
  const answer: unknown = await response.json().catch(() => null);
  return { response, answer: isRecord(answer) ? answer : {} };
}

export type AccessRequest = "mailed" | "limit" | "failed";

/** Asks for an access. It exists only after the link in the mail is used. */
export async function requestAccess(name: string): Promise<AccessRequest> {
  const { answer } = await send("devices", "POST", { name });
  if (answer.error === "ACCESS_LIMIT_REACHED") return "limit";
  if (
    answer.error !== "STEP_UP_REQUIRED" ||
    typeof answer.challenge_id !== "string"
  )
    return "failed";
  const { response } = await send("step-up/magic-link/request", "POST", {
    challenge_id: answer.challenge_id,
  });
  return response.ok ? "mailed" : "failed";
}

export async function revokeAccess(deviceId: string): Promise<boolean> {
  const { response } = await send(
    `devices/${encodeURIComponent(deviceId)}`,
    "DELETE",
  );
  // An access that is already gone is what the person wanted.
  return response.ok || response.status === 404;
}
