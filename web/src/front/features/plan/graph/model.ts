export type Pointer = { activeRevision: string | null; generation: number };
export type Revision = { revision: string; createdAt: string };
export type CompiledNode = { targets: string[]; body: { implementation: string } };
export type Publication = {
  revision: string;
  definition: Definition;
  plan: { nodes: Record<string, CompiledNode>; entries: string[] };
};
export const PATH = "context-path.v1";

type Action = { implementation: string; [key: string]: unknown };
type Branch = { kind: string; id?: string };
type PolicyNode = { body: Action; onPass: Branch; onFail: Branch };
type Policy = { entry: string; maxSteps: number; nodes: Record<string, PolicyNode> };
export type Definition = { request?: Policy | null; researchItem?: Policy | null; release?: Policy | null };

export const object = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === "object" && !Array.isArray(value);

function isPolicy(policy: unknown) {
  return object(policy) && typeof policy.entry === "string" && Number.isInteger(policy.maxSteps)
    && object(policy.nodes) && Object.values(policy.nodes).every((node) =>
      object(node) && object(node.body) && typeof node.body.implementation === "string"
      && object(node.onPass) && typeof node.onPass.kind === "string"
      && object(node.onFail) && typeof node.onFail.kind === "string");
}

// Guard rendering of hand-edited drafts. The server validates reachability and actions at publication.
export function parseDraft(text: string): Definition | null {
  try {
    const value: unknown = JSON.parse(text);
    if (object(value) && Object.entries(value).every(([key, graph]) =>
      ["request", "researchItem", "release"].includes(key) && (graph === null || isPolicy(graph)))) {
      return value as Definition;
    }
  } catch { /* incomplete JSON */ }
  return null;
}

export function pathNodes(draft: Definition) {
  return Object.entries(draft.request?.nodes ?? {}).filter(([, node]) => node.body.implementation === PATH);
}

export function invalidPlacement(draft: Definition) {
  return pathNodes(draft).length > 1 || [draft.researchItem, draft.release].some((graph) =>
    Object.values(graph?.nodes ?? {}).some((node) => node.body.implementation === PATH));
}

export function publishable(draft: Definition) {
  return Object.values(draft).some(Boolean) && !invalidPlacement(draft)
    && pathNodes(draft).every(([, { body }]) => validPath(body));
}

export function addVerifiedPath(
  draft: Definition,
  name: string,
  mode: "classic" | "reevaluate",
  samples: { writer: string; evaluate: string }
): Definition {
  if (invalidPlacement(draft) || pathNodes(draft).length) return draft;
  const next = addPath(draft);
  const [[, node]] = pathNodes(next);
  node.body = {
    implementation: PATH, name, mode, writer: "verified", writerPrompt: samples.writer,
    refined: true, decompose: false, procedure: false,
    ...(mode === "reevaluate" ? { evaluatePrompt: samples.evaluate } : {})
  };
  return next;
}

export function addPath(draft: Definition): Definition {
  const prior = draft.request;
  const nodes = prior?.nodes ?? {};
  let id = "path";
  for (let i = 2; Object.hasOwn(nodes, id); i++) id = "path-" + i;
  return {
    ...draft,
    request: {
      entry: id,
      maxSteps: (prior?.maxSteps ?? 0) + 1,
      nodes: {
        ...nodes,
        [id]: {
          body: { implementation: PATH, name: "", writer: "active" },
          onPass: prior ? { kind: "node", id: prior.entry } : { kind: "resume" },
          onFail: { kind: "reject" },
        },
      },
    },
  };
}

export function editPath(draft: Definition, id: string, field: string, value: string | boolean): Definition {
  const graph = draft.request;
  const node = graph?.nodes[id];
  if (!graph || node?.body.implementation !== PATH) return draft;
  const body = { ...node.body };
  if (value !== "" || field === "name") body[field] = value;
  else delete body[field];
  return { ...draft, request: { ...graph, nodes: { ...graph.nodes, [id]: { ...node, body } } } };
}

export const variables = {
  writerPrompt: ["{{query}}", "{{pairs}}"],
  planPrompt: ["{{schema}}", "{{query}}"],
  selectPrompt: ["{{schema}}", "{{input}}"],
  answerPrompt: ["{{query}}", "{{context}}"],
  evaluatePrompt: ["{{query}}", "{{context}}", "{{answer}}"]
};

export const validSwitches = (body: Action) =>
  [body.decompose, body.procedure, body.refined].every((value) => value === undefined || typeof value === "boolean");

export function validPath(body: Action) {
  if (typeof body.name !== "string" || !body.name.trim() || [...body.name].length > 96) return false;
  if (!validSwitches(body) || typeof body.writer !== "string" || !["active", "request", "citations", "verified"].includes(body.writer)) return false;
  if (body.writer === "verified") {
    if (body.refined !== true || typeof body.writerPrompt !== "string") return false;
    if (body.mode === "reevaluate" && body.evaluatePrompt == null) return false;
    if (body.evaluatePrompt != null && !String(body.evaluatePrompt).includes("{{items}}")) return false;
  } else if (body.writerPrompt != null) return false;
  const validPrompt = (text: unknown, required: string[]) =>
    text == null || (typeof text === "string" && new TextEncoder().encode(text).length <= 32768
      && required.every((key) => text.includes(key)));
  return Object.entries(variables).every(([key, required]) => validPrompt(body[key], required));
}
