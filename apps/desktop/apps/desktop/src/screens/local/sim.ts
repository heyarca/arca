import type { MemoryNode, MemoryNodeKind } from "./Memory";

/*
 * A compact port of BrainEngine's force-directed layout (constants and force
 * model are the literal source values): adaptive Coulomb repulsion, keyword
 * springs, hub gravity, source-lobe anchors, radial containment, velocity
 * damping and a cooling alpha so the map settles and stays clickable.
 */

export const NODE_KINDS: readonly MemoryNodeKind[] = ["user", "preference", "project", "fact", "insight", "session"];

const REPULSION_CAP = 24000;
const SPRING_K = 0.02;
const GRAVITY_K = 0.015;
const DAMPING = 0.82;
const MAX_SPEED = 28;
const MIN_DISTANCE = 24;
const COOLING = 0.982;
const LOBE_K = 0.004;
const CONTAIN_K = 0.06;
const MAX_NODES = 150;

type SimNode = {
  id: string;
  label: string;
  kind: MemoryNodeKind;
  x: number;
  y: number;
  vx: number;
  vy: number;
  group: number;
  degree: number;
  seeded: boolean;
};

export type SimEdge = { id: string; a: string; b: string; strength: number; isInsight: boolean; insightText: string | null };

/** Accumulates into the force arrays without tripping noUncheckedIndexedAccess. */
function addForce(arr: number[], index: number, value: number): void {
  arr[index] = (arr[index] ?? 0) + value;
}

const STOPWORDS = new Set([
  "this", "that", "these", "those", "with", "from", "have", "has", "had",
  "were", "been", "being", "would", "could", "should", "their", "there",
  "which", "about", "into", "only", "some", "more", "than", "then", "them",
  "such", "doing", "does", "done", "your", "what", "when", "where", "will",
  "just", "very", "also", "they", "because", "after", "before", "while",
  "during", "between", "through", "without", "within", "other", "another",
  "every", "each", "much", "many", "most", "least", "over", "under",
  "again", "still", "even", "like", "make", "made", "take", "took",
  "come", "came", "going", "gone", "really", "actually", "probably",
  "here", "well", "want", "need", "know", "think", "thing", "things",
]);

function keywords(text: string): Set<string> {
  const result = new Set<string>();
  for (const word of text.toLowerCase().split(/[^\p{L}\p{N}]+/u)) {
    if (word.length >= 4 && !STOPWORDS.has(word)) result.add(word);
  }
  return result;
}

/** Baseline keyword edges (jaccard >= 0.12, at most three per node). */
export function buildBaselineEdges(nodes: MemoryNode[], textOf: (id: string) => string): SimEdge[] {
  if (nodes.length <= 1) return [];
  const tokens = new Map<string, Set<string>>();
  for (const node of nodes) tokens.set(node.id, keywords(textOf(node.id) || node.label));
  const candidates: { i: number; j: number; strength: number }[] = [];
  for (let i = 0; i < nodes.length; i++) {
    const nodeI = nodes[i];
    const ti = nodeI === undefined ? undefined : tokens.get(nodeI.id);
    if (!ti || ti.size === 0) continue;
    for (let j = i + 1; j < nodes.length; j++) {
      const nodeJ = nodes[j];
      const tj = nodeJ === undefined ? undefined : tokens.get(nodeJ.id);
      if (!tj || tj.size === 0) continue;
      let overlap = 0;
      for (const token of ti) if (tj.has(token)) overlap++;
      if (overlap === 0) continue;
      const union = new Set([...ti, ...tj]).size;
      const jaccard = overlap / Math.max(union, 1);
      if (jaccard >= 0.12) candidates.push({ i, j, strength: Math.min(1, jaccard * 2.5) });
    }
  }
  candidates.sort((a, b) => b.strength - a.strength);
  const degree = new Map<number, number>();
  const edges: SimEdge[] = [];
  for (const candidate of candidates) {
    const nodeA = nodes[candidate.i];
    const nodeB = nodes[candidate.j];
    if (!nodeA || !nodeB) continue;
    const da = degree.get(candidate.i) ?? 0;
    const db = degree.get(candidate.j) ?? 0;
    if (da >= 3 || db >= 3) continue;
    degree.set(candidate.i, da + 1);
    degree.set(candidate.j, db + 1);
    edges.push({
      id: `${nodeA.id}~${nodeB.id}`,
      a: nodeA.id,
      b: nodeB.id,
      strength: candidate.strength,
      isInsight: false,
      insightText: null,
    });
  }
  return edges;
}

function seeded01(seed: number): number {
  let x = BigInt.asUintN(64, BigInt(seed | 0));
  x ^= x >> 33n;
  x = BigInt.asUintN(64, x * 0xff51afd7ed558ccdn);
  x ^= x >> 33n;
  x = BigInt.asUintN(64, x * 0xc4ceb9fe1a85ec53n);
  x ^= x >> 33n;
  return Number(x % 1000000n) / 1000000;
}

function hashId(id: string): number {
  let hash = 0;
  for (let i = 0; i < id.length; i++) hash = (Math.imul(hash, 31) + id.charCodeAt(i)) | 0;
  return hash;
}

export class MemoryLayout {
  nodes: SimNode[] = [];
  edges: SimEdge[] = [];
  alpha = 1;
  private groupCount = 1;
  private simTime = 0;
  private nextFireAt = 1.5;
  firings: { edgeId: string; start: number; duration: number }[] = [];

  get isSettled(): boolean {
    return this.alpha < 0.012;
  }

  /** Rebuilds the graph from view data, keeping surviving node positions. */
  load(nodes: MemoryNode[], edges: SimEdge[]) {
    const cappedNodes = nodes.slice(0, MAX_NODES);
    const groups = new Map<string, number>();
    for (const node of cappedNodes) {
      if (node.source && !groups.has(node.source)) groups.set(node.source, groups.size);
    }
    this.groupCount = Math.max(groups.size, 1);
    const previous = new Map(this.nodes.map((node) => [node.id, node]));
    this.nodes = cappedNodes.map((node) => {
      const kept = previous.get(node.id);
      return {
        id: node.id,
        label: node.label,
        kind: node.kind,
        x: kept?.x ?? 150 + seeded01(hashId(node.id)) * 500,
        y: kept?.y ?? 150 + seeded01(hashId(node.id) ^ 0x5bd1e995) * 500,
        vx: 0,
        vy: 0,
        group: groups.get(node.source) ?? 0,
        degree: 0,
        seeded: kept !== undefined,
      };
    });
    this.alpha = 1;
    this.edges = edges;
    const degreeById = new Map<string, number>();
    for (const edge of this.edges) {
      degreeById.set(edge.a, (degreeById.get(edge.a) ?? 0) + 1);
      degreeById.set(edge.b, (degreeById.get(edge.b) ?? 0) + 1);
    }
    const maxDegree = Math.max(...degreeById.values(), 1);
    for (const node of this.nodes) node.degree = (degreeById.get(node.id) ?? 0) / maxDegree;
  }

  reheat(to = 0.6) {
    this.alpha = Math.max(this.alpha, to);
  }

  private seedUnplaced(width: number, height: number) {
    const cx = width / 2;
    const cy = height / 2;
    const radius = Math.min(width, height) * 0.38;
    let placed = 0;
    this.nodes.forEach((node) => {
      if (node.seeded) return;
      const kindIndex = NODE_KINDS.indexOf(node.kind);
      const angle = (Math.max(kindIndex, 0) / NODE_KINDS.length) * 2 * Math.PI
        + seeded01(hashId(node.id)) * 0.9 - 0.45;
      const r = radius * (0.25 + 0.75 * seeded01(hashId(node.id) ^ 0x9e37));
      node.x = cx + Math.cos(angle) * r;
      node.y = cy + Math.sin(angle) * r;
      node.seeded = true;
      placed += 1;
    });
    if (placed > 0) this.alpha = 1;
  }

  tick(width: number, height: number) {
    const n = this.nodes.length;
    if (n === 0 || width <= 1 || height <= 1) return;
    this.seedUnplaced(width, height);
    this.simTime += 1 / 60;
    this.fireSynapse();
    if (this.isSettled) return;

    const fx = new Array<number>(n).fill(0);
    const fy = new Array<number>(n).fill(0);
    const side = Math.min(width, height);
    const repulsionR = Math.max(40, side * 0.42);
    const repulsionK = Math.min(REPULSION_CAP, (GRAVITY_K * Math.PI * repulsionR ** 3) / Math.max(n, 8));
    const minDist2 = MIN_DISTANCE * MIN_DISTANCE;
    this.nodes.forEach((nodeI, i) => {
      for (let j = i + 1; j < n; j++) {
        const nodeJ = this.nodes[j];
        if (!nodeJ) continue;
        const dx = nodeI.x - nodeJ.x;
        const dy = nodeI.y - nodeJ.y;
        const dist2 = Math.max(dx * dx + dy * dy, minDist2);
        const dist = Math.sqrt(dist2);
        const force = repulsionK / dist2;
        const ux = dx / dist;
        const uy = dy / dist;
        addForce(fx, i, ux * force);
        addForce(fy, i, uy * force);
        addForce(fx, j, -ux * force);
        addForce(fy, j, -uy * force);
      }
    });
    const indexById = new Map(this.nodes.map((node, index) => [node.id, index]));
    for (const edge of this.edges) {
      const i = indexById.get(edge.a);
      const j = indexById.get(edge.b);
      if (i === undefined || j === undefined) continue;
      const nodeA = this.nodes[i];
      const nodeB = this.nodes[j];
      if (!nodeA || !nodeB) continue;
      const dx = nodeB.x - nodeA.x;
      const dy = nodeB.y - nodeA.y;
      const dist = Math.max(Math.sqrt(dx * dx + dy * dy), 1);
      const rest = Math.max(30, 130 - 90 * Math.min(Math.max(edge.strength, 0), 1));
      const force = SPRING_K * (dist - rest);
      const ux = dx / dist;
      const uy = dy / dist;
      addForce(fx, i, ux * force);
      addForce(fy, i, uy * force);
      addForce(fx, j, -ux * force);
      addForce(fy, j, -uy * force);
    }
    const cx = width / 2;
    const cy = height / 2;
    const containR = Math.max(40, side * 0.42);
    this.nodes.forEach((node, i) => {
      const hubPull = GRAVITY_K * (0.6 + 0.9 * node.degree);
      addForce(fx, i, (cx - node.x) * hubPull);
      addForce(fy, i, (cy - node.y) * hubPull);
      if (this.groupCount > 1) {
        const angle = node.group * 2.399963;
        const ax = cx + Math.cos(angle) * containR * 0.45;
        const ay = cy + Math.sin(angle) * containR * 0.45;
        addForce(fx, i, (ax - node.x) * LOBE_K);
        addForce(fy, i, (ay - node.y) * LOBE_K);
      }
    });
    this.nodes.forEach((node, i) => {
      const dx = node.x - cx;
      const dy = node.y - cy;
      const r = Math.sqrt(dx * dx + dy * dy);
      if (r > containR) {
        const pull = ((r - containR) * CONTAIN_K) / Math.max(r, 1);
        addForce(fx, i, -dx * pull);
        addForce(fy, i, -dy * pull);
      }
    });
    this.alpha *= COOLING;
    const speedClamp = Math.min(MAX_SPEED, Math.max(4, side * 0.4)) * Math.max(this.alpha, 0.05);
    this.nodes.forEach((node, i) => {
      let vx = (node.vx + (fx[i] ?? 0) * this.alpha) * DAMPING;
      let vy = (node.vy + (fy[i] ?? 0) * this.alpha) * DAMPING;
      const speed = Math.sqrt(vx * vx + vy * vy);
      if (speed > speedClamp) {
        vx *= speedClamp / speed;
        vy *= speedClamp / speed;
      }
      node.x += vx;
      node.y += vy;
      node.vx = vx;
      node.vy = vy;
    });
  }

  radius(node: SimNode, width: number, height: number): number {
    const containmentRadius = Math.min(width, height) * 0.42;
    const spacing = Math.sqrt((Math.PI * containmentRadius * containmentRadius) / Math.max(this.nodes.length, 1));
    return (12 + 18 * node.degree) * Math.min(1, spacing / 60);
  }

  /** Degree >= 1/3 or selected renders the large label, like the Swift graph. */
  labelSize(node: SimNode, selected: string | null): "large" | "small" {
    return node.degree >= 1 / 3 || node.id === selected ? "large" : "small";
  }

  private fireSynapse() {
    if (this.simTime >= this.nextFireAt && this.edges.length > 0) {
      const insightEdges = this.edges.filter((edge) => edge.isInsight);
      const pool = insightEdges.length === 0 ? this.edges : [...this.edges, ...insightEdges];
      const edge = pool[Math.floor(Math.random() * pool.length)];
      if (edge) this.firings.push({ edgeId: edge.id, start: this.simTime, duration: 0.7 + Math.random() * 0.4 });
      this.nextFireAt = this.simTime + 1.2 + Math.random() * 1.6;
    }
    this.firings = this.firings.filter((firing) => this.simTime - firing.start <= firing.duration);
  }

  firingProgress(firing: { start: number; duration: number }): number {
    const raw = Math.min(Math.max((this.simTime - firing.start) / firing.duration, 0), 1);
    return raw < 0.5 ? 2 * raw * raw : 1 - ((-2 * raw + 2) ** 2) / 2;
  }
}

/** nodeMatches — case- and diacritic-insensitive contains over text + label. */
export function nodeMatches(haystack: string, query: string): boolean {
  const trimmed = query.trim();
  if (!trimmed) return true;
  const fold = (value: string) => value.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
  return fold(haystack).includes(fold(trimmed));
}
