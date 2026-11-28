import type { S3Bucket } from "@s3m/shared";
import type { ParsedUrlQuery } from "querystring";

const BUCKETS_ROUTE = "/browse";

const prefixFromSegments = (segments: readonly string[]): string =>
   segments.length ? `${segments.join("/")}/` : "";

const segmentsFromKey = (key: string): string[] =>
   key
      .split("/")
      .filter(
         (segment, index, all) => segment !== "" || index < all.length - 1
      );

const segmentsFromObjectKey = (key: string): string[] =>
   key === "" ? [] : key.split("/");

// the static export has no dynamic routes, so the bucket and path travel in the query.
const folderHref = (
   serverId: string,
   bucketName: string,
   segments: readonly string[]
) => ({
   pathname: BUCKETS_ROUTE,
   query: {
      server: serverId,
      bucket: bucketName,
      ...(segments.length ? { prefix: prefixFromSegments(segments) } : {}),
   },
});

// a member limited to one folder has nothing to see above it
const bucketEntryHref = (
   serverId: string,
   { name, folders }: Pick<S3Bucket, "name" | "folders">
) =>
   folderHref(
      serverId,
      name,
      folders?.length === 1 ? segmentsFromKey(folders[0]!) : []
   );

const objectHref = (serverId: string, bucketName: string, key: string) => ({
   pathname: BUCKETS_ROUTE,
   query: { server: serverId, bucket: bucketName, key, view: "object" },
});

const scopedBucketHref = (serverId: string, query: ParsedUrlQuery) => ({
   pathname: BUCKETS_ROUTE,
   query: { ...query, server: serverId },
});

type BucketRoute = {
   serverId: string;
   bucketName: string;
   path: string[];
   isObjectView: boolean;
};

const one = (v: string | string[] | undefined): string =>
   typeof v === "string" ? v : "";

const bucketRoute = (query: ParsedUrlQuery): BucketRoute => {
   const isObjectView = query.view === "object";
   return {
      serverId: one(query.server),
      bucketName: one(query.bucket),
      path: isObjectView
         ? segmentsFromObjectKey(one(query.key))
         : segmentsFromKey(one(query.prefix)),
      isObjectView,
   };
};

export {
   bucketEntryHref,
   bucketRoute,
   folderHref,
   objectHref,
   prefixFromSegments,
   scopedBucketHref,
   segmentsFromKey,
   segmentsFromObjectKey,
};
