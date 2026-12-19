import { sveltekit } from "@sveltejs/kit/vite";
import { defineConfig } from "vite";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createPublicWebAssetsPlugin } from "./scripts/generate-public-web-assets.mjs";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

const LOCAL_BASEMAP_PREFIX = "/local-basemap/";
const proofApiProxyTarget =
  process.env.AUTH_PASSKEY_PROOF_PROXY_TARGET ?? "http://127.0.0.1:8080";
const GERMANY_PROOF_ARTIFACT_ENV = "GERMANY_BASEMAP_PROOF_ARTIFACT";
const GERMANY_PROOF_METADATA_ENV = "GERMANY_BASEMAP_PROOF_METADATA";

function resolveGermanyProofFile(
  envName: string,
  expectedSuffix: string,
): string | null {
  const raw = process.env[envName];
  if (!raw) return null;
  if (!path.isAbsolute(raw)) {
    throw new Error(
      `[local-basemap-serve] ${envName} must be an absolute path`,
    );
  }
  const absolute = path.resolve(raw);
  if (!fs.existsSync(absolute)) {
    throw new Error(
      `[local-basemap-serve] ${envName} does not exist: ${absolute}`,
    );
  }
  const info = fs.lstatSync(absolute);
  if (info.isSymbolicLink() || !info.isFile()) {
    throw new Error(
      `[local-basemap-serve] ${envName} must be a non-symlink regular file`,
    );
  }
  if (fs.realpathSync(absolute) !== absolute) {
    throw new Error(
      `[local-basemap-serve] ${envName} must not traverse a symlink`,
    );
  }
  if (!absolute.endsWith(expectedSuffix)) {
    throw new Error(
      `[local-basemap-serve] ${envName} must end with ${expectedSuffix}`,
    );
  }
  return absolute;
}

function createLocalBasemapMiddleware() {
  const repoRoot = path.resolve(__dirname, "../../");
  const mapStyleDir = path.resolve(repoRoot, "map-style");
  const buildBasemapDir = path.resolve(repoRoot, "build", "basemap");
  const germanyProofArtifact = resolveGermanyProofFile(
    GERMANY_PROOF_ARTIFACT_ENV,
    ".pmtiles",
  );
  const germanyProofMetadata = resolveGermanyProofFile(
    GERMANY_PROOF_METADATA_ENV,
    ".meta.json",
  );
  if ((germanyProofArtifact === null) !== (germanyProofMetadata === null)) {
    throw new Error(
      `[local-basemap-serve] ${GERMANY_PROOF_ARTIFACT_ENV} and ${GERMANY_PROOF_METADATA_ENV} must be set together`,
    );
  }
  if (
    germanyProofArtifact !== null &&
    germanyProofMetadata !== null &&
    path.dirname(germanyProofArtifact) !== path.dirname(germanyProofMetadata)
  ) {
    throw new Error(
      "[local-basemap-serve] Germany proof artifact and metadata must share one directory",
    );
  }

  const pipeStreamSafe = (
    stream: fs.ReadStream,
    res: import("http").ServerResponse,
  ) => {
    stream.on("error", (err) => {
      console.error("[local-basemap-serve] Stream error:", err);
      if (!res.headersSent) {
        res.statusCode = 500;
        res.end("Internal Server Error");
      } else {
        res.destroy(err);
      }
    });
    stream.pipe(res);
  };

  return (
    req: import("http").IncomingMessage,
    res: import("http").ServerResponse,
    next: () => void,
  ) => {
    if (!req.url) return next();

    let pathname: string;
    try {
      pathname = decodeURIComponent(req.url.split("?")[0]);
      if (pathname.includes("\0")) throw new Error("Null bytes not allowed");
    } catch {
      res.statusCode = 400;
      res.end("Bad Request");
      return;
    }

    const safeRelPath = pathname
      .replace(/^\/+/, "")
      .replace(/^local-basemap\//, "");

    const baseDir =
      safeRelPath.endsWith(".pmtiles") || safeRelPath.endsWith(".meta.json")
        ? buildBasemapDir
        : mapStyleDir;

    const proofTarget =
      safeRelPath === "basemap-germany.pmtiles"
        ? germanyProofArtifact
        : safeRelPath === "basemap-germany.meta.json"
          ? germanyProofMetadata
          : null;
    const targetPath =
      proofTarget ?? path.resolve(path.join(baseDir, safeRelPath));
    if (
      proofTarget === null &&
      !targetPath.startsWith(baseDir + path.sep) &&
      targetPath !== baseDir
    ) {
      res.statusCode = 403;
      res.end("Forbidden");
      return;
    }

    if (!fs.existsSync(targetPath)) {
      res.statusCode = 404;
      res.end("Not found");
      return;
    }

    res.setHeader("Access-Control-Allow-Origin", "*");
    res.setHeader("Cache-Control", "no-cache, must-revalidate");
    res.setHeader("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS");
    res.setHeader("Access-Control-Allow-Headers", "Range, If-None-Match");
    res.setHeader(
      "Access-Control-Expose-Headers",
      "ETag, Content-Length, Content-Range, Accept-Ranges",
    );
    res.setHeader("Accept-Ranges", "bytes");

    if (req.method === "OPTIONS") {
      res.statusCode = 204;
      res.end();
      return;
    }

    if (safeRelPath.endsWith(".pmtiles")) {
      res.setHeader("Content-Type", "application/octet-stream");
    } else if (safeRelPath.endsWith(".json")) {
      res.setHeader("Content-Type", "application/json");
    } else if (safeRelPath.endsWith(".pbf")) {
      res.setHeader("Content-Type", "application/x-protobuf");
    } else if (safeRelPath.endsWith(".png")) {
      res.setHeader("Content-Type", "image/png");
    } else if (safeRelPath.endsWith(".svg")) {
      res.setHeader("Content-Type", "image/svg+xml");
    }

    const stat = fs.statSync(targetPath);
    if (!stat.isFile()) {
      res.statusCode = 403;
      res.end("Forbidden");
      return;
    }

    const range = req.headers.range;
    if (range) {
      const parts = range
        .replace(/bytes=/, "")
        .trim()
        .split("-");
      if (parts.length > 2 || parts[0] === "") {
        res.statusCode = 416;
        res.setHeader("Content-Range", `bytes */${stat.size}`);
        res.end();
        return;
      }

      const start = parseInt(parts[0], 10);
      const end = parts[1] ? parseInt(parts[1], 10) : stat.size - 1;
      if (
        isNaN(start) ||
        start < 0 ||
        start >= stat.size ||
        (parts[1] !== undefined &&
          parts[1] !== "" &&
          (isNaN(end) || end < start || end >= stat.size))
      ) {
        res.statusCode = 416;
        res.setHeader("Content-Range", `bytes */${stat.size}`);
        res.end();
        return;
      }

      const chunksize = end - start + 1;
      res.statusCode = 206;
      res.setHeader("Content-Range", `bytes ${start}-${end}/${stat.size}`);
      res.setHeader("Content-Length", chunksize);

      if (req.method === "HEAD") {
        res.end();
      } else {
        pipeStreamSafe(fs.createReadStream(targetPath, { start, end }), res);
      }
      return;
    }

    res.setHeader("Content-Length", stat.size);
    if (req.method === "HEAD") {
      res.end();
    } else {
      pipeStreamSafe(fs.createReadStream(targetPath), res);
    }
  };
}

export default defineConfig({
  plugins: [
    createPublicWebAssetsPlugin(),
    sveltekit(),
    {
      name: "kit-client-chunk",
      config(config, { command }) {
        if (command !== "build" || config.build?.ssr) return;

        return {
          build: {
            rollupOptions: {
              output: {
                onlyExplicitManualChunks: false,
                manualChunks(id) {
                  // Coalesce the Kit bootstrap with the modules it already imports statically.
                  if (
                    id.endsWith(
                      "/node_modules/@sveltejs/kit/src/runtime/client/client.js",
                    )
                  ) {
                    return "kit-client";
                  }
                },
              },
            },
          },
        };
      },
    },
    {
      name: "local-basemap-serve",
      configurePreviewServer(server) {
        server.middlewares.use(
          LOCAL_BASEMAP_PREFIX,
          createLocalBasemapMiddleware(),
        );
      },
      configureServer(server) {
        server.middlewares.use(
          LOCAL_BASEMAP_PREFIX,
          createLocalBasemapMiddleware(),
        );
      },
    },
  ],
  server: {
    proxy: {
      "/api": {
        target: "http://127.0.0.1:8080",
        changeOrigin: true,
      },
    },
  },
  preview: {
    port: process.env.PREVIEW_PORT
      ? parseInt(process.env.PREVIEW_PORT, 10) || 4173
      : 4173,
    strictPort: true,
    proxy:
      process.env.AUTH_PASSKEY_PROOF_PROXY === "1"
        ? {
            "/api": {
              target: proofApiProxyTarget,
              changeOrigin: true,
            },
          }
        : undefined,
  },
  // Expose PUBLIC_ prefixed env vars to import.meta.env for public build-time
  // settings (VITE_ is always included by default). NOTE: this is a convenience
  // for reading env at runtime — it is NOT what keeps the CARTO URL out of a
  // local-sovereign bundle. That guarantee comes from the build-time generator
  // (scripts/generate-basemap-config.js), which simply never emits the remote
  // URL unless PUBLIC_BASEMAP_MODE=remote-style.
  envPrefix: ["VITE_", "PUBLIC_"],
});
