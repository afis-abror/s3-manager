import { describe, expect, it } from "vitest";
import {
   bucketEntryHref,
   bucketRoute,
   folderHref,
   objectHref,
   prefixFromSegments,
   scopedBucketHref,
   segmentsFromKey,
   segmentsFromObjectKey,
} from "./paths";

const BUCKETS_ROUTE = "/browse";
const SERVER = "server-a";

const routeOf = (href: { query: Record<string, unknown> }) =>
   bucketRoute(href.query as Parameters<typeof bucketRoute>[0]);

describe("bucket links", () => {
   it("carry the server, bucket and folder in the query", () => {
      expect(folderHref(SERVER, "backups", ["docs", "2026"])).toEqual({
         pathname: BUCKETS_ROUTE,
         query: { server: SERVER, bucket: "backups", prefix: "docs/2026/" },
      });
      expect(folderHref(SERVER, "backups", [])).toEqual({
         pathname: BUCKETS_ROUTE,
         query: { server: SERVER, bucket: "backups" },
      });
      expect(objectHref(SERVER, "backups", "docs/report.pdf")).toEqual({
         pathname: BUCKETS_ROUTE,
         query: {
            server: SERVER,
            bucket: "backups",
            key: "docs/report.pdf",
            view: "object",
         },
      });
   });

   it.each(["docs/../secret.txt", "a//b.txt", "./x", "docs/", "plain.txt"])(
      "round-trips the object key %j",
      (key) => {
         const route = routeOf(objectHref(SERVER, "b", key));
         expect(route.path.join("/")).toBe(key);
         expect(route.isObjectView).toBe(true);
      }
   );

   it.each(["docs/../", "a//", "./", "docs/2026/"])(
      "round-trips the folder prefix %j",
      (prefix) => {
         const route = routeOf(
            folderHref(SERVER, "b", segmentsFromKey(prefix))
         );
         expect(prefixFromSegments(route.path)).toBe(prefix);
      }
   );

   it("opens a member limited to one folder inside it", () => {
      expect(
         bucketEntryHref(SERVER, { name: "site", folders: ["landing/"] }).query
      ).toEqual({ server: SERVER, bucket: "site", prefix: "landing/" });
      expect(
         bucketEntryHref(SERVER, { name: "site", folders: null }).query
      ).toEqual({ server: SERVER, bucket: "site" });
   });

   it("ignores repeated query values rather than guessing one", () => {
      expect(
         bucketRoute({ server: ["a", "b"], bucket: "site", prefix: "docs/" })
      ).toEqual({
         serverId: "",
         bucketName: "site",
         path: ["docs"],
         isObjectView: false,
      });
   });

   it("cannot be pointed at another server through its query", () => {
      expect(
         scopedBucketHref(SERVER, { server: "other", bucket: "site" }).query
      ).toEqual({ server: SERVER, bucket: "site" });
   });
});

describe("path segments", () => {
   it.each([
      ["", []],
      ["report.pdf", ["report.pdf"]],
      ["docs/2026/report.pdf", ["docs", "2026", "report.pdf"]],
      ["docs/2026/", ["docs", "2026"]],
   ])("splits the prefix %j into segments", (key, segments) => {
      expect(segmentsFromKey(key)).toEqual(segments);
   });

   it.each([
      ["", []],
      ["report.pdf", ["report.pdf"]],
      ["docs/", ["docs", ""]],
   ])("splits the object key %j without losing a segment", (key, segments) => {
      expect(segmentsFromObjectKey(key)).toEqual(segments);
   });
});
