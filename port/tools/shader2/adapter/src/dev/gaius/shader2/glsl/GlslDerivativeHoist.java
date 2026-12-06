// minecraft-web by chiikabu (https://github.com/chiikabu)

// Modified by Gaius: package renamed to dev.gaius.shader2.glsl; see NOTICE (portions derived from chiikabu/webcraft, Apache-2.0).
package dev.gaius.shader2.glsl;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Predicate;

/**
 * Rewrites implicit-derivative ops ({@code texture}, {@code dFdx}, {@code dFdy}, {@code fwidth})
 * inside branches and loops so ANGLE's D3D backend does not flatten them: single-level
 * {@code texture} becomes {@code textureLod(..., 0.0)}, while mipmapped {@code texture} and
 * derivatives hoist their gradients before the outermost control statement. Insertions stay on
 * existing lines so compiler error line numbers do not shift.
 */
public final class GlslDerivativeHoist {
	public static final class Result {
		public String source;
		public int lod0;
		public int hoisted;
		public int kept;
		public final List<String> notes = new ArrayList<>();
	}

	private static final Set<String> TYPES = new HashSet<>(Arrays.asList(
		"float", "int", "uint", "bool", "vec2", "vec3", "vec4", "ivec2", "ivec3", "ivec4", "uvec2", "uvec3", "uvec4",
		"bvec2", "bvec3", "bvec4", "mat2", "mat3", "mat4"));
	private static final Set<String> QUALIFIERS = new HashSet<>(Arrays.asList(
		"const", "highp", "mediump", "lowp", "in", "out", "inout", "flat", "uniform", "smooth", "centroid"));
	private static final Set<String> DERIVATIVES = new HashSet<>(Arrays.asList("dFdx", "dFdy", "fwidth"));

	private static final int BLOCK = 0;
	private static final int IF = 1;
	private static final int FOR = 2;
	private static final int WHILE = 3;
	private static final int SWITCH = 4;
	private static final int DO = 5;
	private static final int SIMPLE = 6;

	private static final class Tok {
		final String t;
		final int s;
		final int e;
		final boolean id;

		Tok(final String t, final int s, final int e, final boolean id) {
			this.t = t;
			this.s = s;
			this.e = e;
			this.id = id;
		}
	}

	private static final class Node {
		final int type;
		final int a;
		int b = -1;
		int ho = -1;
		int hc = -1;
		final Node parent;
		final List<Node> kids = new ArrayList<>(2);

		Node(final int type, final int a, final Node parent) {
			this.type = type;
			this.a = a;
			this.parent = parent;
		}
	}

	private static final class Decl {
		final String name;
		final int ia;
		final int ib;

		Decl(final String name, final int ia, final int ib) {
			this.name = name;
			this.ia = ia;
			this.ib = ib;
		}
	}

	private static final class Fn {
		String name;
		int a;
		int b;
		final Map<String, String> params = new HashMap<>();
	}

	private static final class Edit {
		final int a;
		final int b;
		final String ins;
		int index;

		Edit(final int a, final int b, final String ins) {
			this.a = a;
			this.b = b;
			this.ins = ins;
		}
	}

	private final String src;
	private final Tok[] toks;
	private final Map<String, String> samplers = new HashMap<>();
	private final Map<String, String> globalTypes = new HashMap<>();
	private final Set<String> userFunctions = new HashSet<>();
	private String fail;
	private boolean approx;
	private int callToken;
	private List<Node> chain;
	private Node region;

	private GlslDerivativeHoist(final String src) {
		this.src = src;
		this.toks = tokenize(src);
	}

	public static Result rewrite(final String src, final Predicate<String> singleLevel) {
		Result res = new Result();
		res.source = src;
		if (src == null || (src.indexOf("texture") < 0 && src.indexOf("dFd") < 0 && src.indexOf("fwidth") < 0)) {
			return res;
		}
		try {
			new GlslDerivativeHoist(src).run(res, singleLevel);
		} catch (RuntimeException e) {
			res.source = src;
			res.notes.add("not rewritten: " + e);
		}
		return res;
	}

	private static boolean isIdStart(final char c) {
		return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || c == '_';
	}

	private static boolean isDigit(final char c) {
		return c >= '0' && c <= '9';
	}

	private static Tok[] tokenize(final String src) {
		List<Tok> out = new ArrayList<>(src.length() / 4);
		int i = 0;
		int n = src.length();
		while (i < n) {
			char c = src.charAt(i);
			if (c == ' ' || c == '\t' || c == '\n' || c == '\r') {
				i++;
				continue;
			}
			if (c == '#') {
				int e = src.indexOf('\n', i);
				i = e < 0 ? n : e;
				continue;
			}
			if (c == '/' && i + 1 < n && src.charAt(i + 1) == '/') {
				int e = src.indexOf('\n', i);
				i = e < 0 ? n : e;
				continue;
			}
			if (c == '/' && i + 1 < n && src.charAt(i + 1) == '*') {
				int e = src.indexOf("*/", i + 2);
				i = e < 0 ? n : e + 2;
				continue;
			}
			int s = i;
			if (isIdStart(c)) {
				i++;
				while (i < n && (isIdStart(src.charAt(i)) || isDigit(src.charAt(i)))) {
					i++;
				}
				out.add(new Tok(src.substring(s, i), s, i, true));
				continue;
			}
			if (isDigit(c) || (c == '.' && i + 1 < n && isDigit(src.charAt(i + 1)))) {
				i++;
				while (i < n) {
					c = src.charAt(i);
					if (isDigit(c) || c == '.' || (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z')) {
						if ((c == 'e' || c == 'E') && i + 1 < n && (src.charAt(i + 1) == '+' || src.charAt(i + 1) == '-')) {
							i += 2;
							continue;
						}
						i++;
					} else {
						break;
					}
				}
				out.add(new Tok(src.substring(s, i), s, i, false));
				continue;
			}
			String three = src.substring(i, Math.min(n, i + 3));
			String two = src.substring(i, Math.min(n, i + 2));
			if (three.equals("<<=") || three.equals(">>=")) {
				i += 3;
			} else if (two.equals("==") || two.equals("!=") || two.equals("<=") || two.equals(">=") || two.equals("&&") || two.equals("||")
				|| two.equals("++") || two.equals("--") || two.equals("+=") || two.equals("-=") || two.equals("*=") || two.equals("/=")
				|| two.equals("%=") || two.equals("<<") || two.equals(">>") || two.equals("&=") || two.equals("|=") || two.equals("^=")
				|| two.equals("^^")) {
				i += 2;
			} else {
				i++;
			}
			out.add(new Tok(src.substring(s, i), s, i, false));
		}
		return out.toArray(new Tok[0]);
	}

	private boolean is(final int i, final String t) {
		return i >= 0 && i < this.toks.length && this.toks[i].t.equals(t);
	}

	private int match(final int open, final String a, final String b) {
		int d = 0;
		for (int i = open; i < this.toks.length; i++) {
			String t = this.toks[i].t;
			if (t.equals(a)) {
				d++;
			} else if (t.equals(b)) {
				d--;
				if (d == 0) {
					return i;
				}
			}
		}
		return -1;
	}

	private int need(final int index) {
		if (index < 0) {
			throw new IllegalStateException("unbalanced");
		}
		return index;
	}

	private Node parseStmt(final int i, final Node parent) {
		if (i >= this.toks.length) {
			throw new IllegalStateException("statement past the end");
		}
		String t = this.toks[i].t;
		if (t.equals("{")) {
			Node node = new Node(BLOCK, i, parent);
			int k = i + 1;
			while (k < this.toks.length && !this.toks[k].t.equals("}")) {
				Node c = this.parseStmt(k, node);
				node.kids.add(c);
				k = c.b + 1;
			}
			node.b = k;
			return node;
		}
		if (t.equals("if")) {
			// An else-if chain is walked in a loop: a pack's material table is hundreds of links long
			Node top = new Node(IF, i, parent);
			Node cur = top;
			List<Node> links = new ArrayList<>();
			for (;;) {
				links.add(cur);
				cur.ho = cur.a + 1;
				cur.hc = this.need(this.match(cur.ho, "(", ")"));
				Node then = this.parseStmt(cur.hc + 1, cur);
				cur.kids.add(then);
				cur.b = then.b;
				if (!this.is(then.b + 1, "else")) {
					break;
				}
				if (this.is(then.b + 2, "if")) {
					Node next = new Node(IF, then.b + 2, cur);
					cur.kids.add(next);
					cur = next;
					continue;
				}
				Node otherwise = this.parseStmt(then.b + 2, cur);
				cur.kids.add(otherwise);
				cur.b = otherwise.b;
				break;
			}
			for (int k = links.size() - 2; k >= 0; k--) {
				links.get(k).b = links.get(k + 1).b;
			}
			return top;
		}
		if (t.equals("for") || t.equals("while") || t.equals("switch")) {
			Node node = new Node(t.equals("for") ? FOR : t.equals("while") ? WHILE : SWITCH, i, parent);
			node.ho = i + 1;
			node.hc = this.need(this.match(i + 1, "(", ")"));
			Node body = this.parseStmt(node.hc + 1, node);
			node.kids.add(body);
			node.b = body.b;
			return node;
		}
		if (t.equals("do")) {
			Node node = new Node(DO, i, parent);
			Node body = this.parseStmt(i + 1, node);
			node.kids.add(body);
			int j = this.need(this.match(body.b + 2, "(", ")"));
			node.b = j + 1;
			return node;
		}
		int d = 0;
		int k = i;
		for (; k < this.toks.length; k++) {
			String x = this.toks[k].t;
			if (x.equals("(") || x.equals("[") || x.equals("{")) {
				d++;
			} else if (x.equals(")") || x.equals("]") || x.equals("}")) {
				if (d == 0) {
					k--;
					break;
				}
				d--;
			} else if (x.equals(";") && d == 0) {
				break;
			}
		}
		Node node = new Node(SIMPLE, i, parent);
		// always consumes at least one token, whatever the text
		node.b = Math.max(i, Math.min(k, this.toks.length - 1));
		return node;
	}

	private List<Decl> declsOf(final int a, final int b) {
		List<Decl> out = new ArrayList<>(1);
		int i = a;
		while (i <= b && QUALIFIERS.contains(this.toks[i].t)) {
			i++;
		}
		if (i > b || !TYPES.contains(this.toks[i].t)) {
			return out;
		}
		i++;
		while (i <= b) {
			if (!this.toks[i].id) {
				return out;
			}
			String name = this.toks[i].t;
			int ia = 1;
			int ib = 0;
			i++;
			if (this.is(i, "[")) {
				return out;
			}
			if (this.is(i, "=")) {
				ia = i + 1;
				int d = 0;
				int k = ia;
				for (; k <= b; k++) {
					String x = this.toks[k].t;
					if (x.equals("(") || x.equals("[")) {
						d++;
					} else if (x.equals(")") || x.equals("]")) {
						d--;
					} else if ((x.equals(",") || x.equals(";")) && d == 0) {
						break;
					}
				}
				ib = k - 1;
				i = k;
			}
			out.add(new Decl(name, ia, ib));
			if (this.is(i, ",")) {
				i++;
				continue;
			}
			break;
		}
		return out;
	}

	private static boolean isControl(final Node n) {
		return n.type == IF || n.type == FOR || n.type == WHILE || n.type == DO || n.type == SWITCH;
	}

	private static Node leafAt(final Node root, final int ti) {
		Node node = root;
		for (;;) {
			Node next = null;
			for (int i = 0; i < node.kids.size(); i++) {
				Node k = node.kids.get(i);
				if (ti >= k.a && ti <= k.b) {
					next = k;
					break;
				}
			}
			if (next == null) {
				return node;
			}
			node = next;
		}
	}

	private boolean assignedIn(final int a, final int b, final String name, final int skipTok) {
		for (int i = a; i <= b; i++) {
			Tok t = this.toks[i];
			if (!t.id || i == skipTok || !t.t.equals(name)) {
				continue;
			}
			if (i > 0 && this.toks[i - 1].t.equals(".")) {
				continue;
			}
			String nx = i + 1 < this.toks.length ? this.toks[i + 1].t : "";
			String pv = i > 0 ? this.toks[i - 1].t : "";
			if (nx.equals("=") || nx.equals("+=") || nx.equals("-=") || nx.equals("*=") || nx.equals("/=") || nx.equals("%=")
				|| nx.equals("++") || nx.equals("--") || pv.equals("++") || pv.equals("--")) {
				return true;
			}
		}
		return false;
	}

	private String text(final int a, final int b) {
		return a > b ? "" : this.src.substring(this.toks[a].s, this.toks[b].e);
	}

	private String substitute(final int a, final int b, final int level) {
		if (level > 10) {
			this.fail = "too deep";
			return "";
		}
		StringBuilder out = new StringBuilder();
		for (int q = a; q <= b && this.fail == null; q++) {
			Tok tq = this.toks[q];
			String sep = q > a ? this.src.substring(this.toks[q - 1].e, tq.s) : "";
			if (!tq.id || (q > 0 && this.toks[q - 1].t.equals("."))) {
				out.append(sep).append(tq.t);
				continue;
			}
			String name = tq.t;
			if (this.is(q + 1, "(")) {
				if (this.userFunctions.contains(name) || name.equals("texture") || name.equals("textureLod") || name.equals("texelFetch")
					|| DERIVATIVES.contains(name)) {
					this.fail = "calls " + name;
					return "";
				}
				out.append(sep).append(name);
				continue;
			}
			if (TYPES.contains(name) || name.equals("true") || name.equals("false")) {
				out.append(sep).append(name);
				continue;
			}
			Decl found = null;
			boolean loop = false;
			for (int ci = 0; ci < this.chain.size() && found == null; ci++) {
				Node anc = this.chain.get(ci);
				if (anc.type == FOR && anc.ho >= 0) {
					for (Decl d : this.declsOf(anc.ho + 1, anc.hc - 1)) {
						if (d.name.equals(name)) {
							found = d;
							loop = true;
						}
					}
				}
				if (anc.type == BLOCK) {
					for (int s2 = 0; s2 < anc.kids.size(); s2++) {
						Node kid = anc.kids.get(s2);
						if (kid.a > this.callToken) {
							break;
						}
						if (kid.type != SIMPLE) {
							continue;
						}
						for (Decl d : this.declsOf(kid.a, kid.b)) {
							if (d.name.equals(name) && d.ia <= this.callToken) {
								found = d;
								loop = false;
							}
						}
					}
				}
				if (anc == this.region) {
					break;
				}
			}
			if (found != null) {
				if (found.ia > found.ib) {
					this.fail = name + " has no initialiser";
					return "";
				}
				// A local that is updated later (uv += step, coord = coord.yx + k) is taken at its first
				// value: the derivative is the same for any update that adds or permutes.
				if (!loop && this.assignedIn(this.region.a, this.region.b, name, found.ia - 2)) {
					this.approx = true;
				}
				out.append(sep).append('(').append(this.substitute(found.ia, found.ib, level + 1)).append(')');
				continue;
			}
			if (this.assignedIn(this.region.a, this.region.b, name, -1)) {
				this.approx = true;
			}
			out.append(sep).append(name);
		}
		return out.toString();
	}

	private static boolean isSwizzle(final String s) {
		if (s.isEmpty() || s.length() > 4) {
			return false;
		}
		for (int i = 0; i < s.length(); i++) {
			if ("xyzwrgbastpq".indexOf(s.charAt(i)) < 0) {
				return false;
			}
		}
		return true;
	}

	private void run(final Result res, final Predicate<String> singleLevel) {
		Tok[] toks = this.toks;
		List<Fn> funcs = new ArrayList<>();
		for (int i = 0; i < toks.length; i++) {
			String t = toks[i].t;
			if (t.equals("{")) {
				if (i > 0 && toks[i - 1].t.equals(")")) {
					int po = i - 1;
					int dd = 0;
					for (; po >= 0; po--) {
						if (toks[po].t.equals(")")) {
							dd++;
						} else if (toks[po].t.equals("(")) {
							dd--;
							if (dd == 0) {
								break;
							}
						}
					}
					if (po >= 2 && toks[po - 1].id) {
						int close = this.match(i, "{", "}");
						if (close > 0) {
							Fn fn = new Fn();
							fn.name = toks[po - 1].t;
							fn.a = i;
							fn.b = close;
							for (int p = po + 1; p < i - 1; p++) {
								if (TYPES.contains(toks[p].t) && toks[p + 1].id) {
									fn.params.put(toks[p + 1].t, toks[p].t);
								}
							}
							funcs.add(fn);
							this.userFunctions.add(fn.name);
							i = close;
							continue;
						}
					}
				}
				int c2 = this.match(i, "{", "}");
				if (c2 > 0) {
					i = c2;
				}
				continue;
			}
			if (toks[i].id && i + 1 < toks.length && toks[i + 1].id) {
				if (t.startsWith("sampler") || t.startsWith("isampler") || t.startsWith("usampler")) {
					this.samplers.put(toks[i + 1].t, t);
				} else if (TYPES.contains(t) && i + 2 < toks.length
					&& (toks[i + 2].t.equals(";") || toks[i + 2].t.equals("=") || toks[i + 2].t.equals(","))) {
					this.globalTypes.put(toks[i + 1].t, t);
				}
			}
		}

		List<Edit> edits = new ArrayList<>();
		int counter = 0;
		for (Fn fn : funcs) {
			Node root;
			try {
				root = this.parseStmt(fn.a, null);
			} catch (RuntimeException e) {
				res.notes.add(fn.name + ": parse failed");
				continue;
			}
			Map<String, String> shared = new HashMap<>();
			for (int ti = fn.a + 1; ti < fn.b; ti++) {
				Tok tk = toks[ti];
				if (!tk.id || !this.is(ti + 1, "(")) {
					continue;
				}
				boolean isTex = tk.t.equals("texture");
				boolean isDeriv = DERIVATIVES.contains(tk.t);
				if (!isTex && !isDeriv) {
					continue;
				}
				if (toks[ti - 1].t.equals(".")) {
					continue;
				}
				int close = this.match(ti + 1, "(", ")");
				if (close < 0) {
					continue;
				}
				List<int[]> args = new ArrayList<>(3);
				int d = 0;
				int st = ti + 2;
				for (int k = ti + 2; k < close; k++) {
					String x = toks[k].t;
					if (x.equals("(") || x.equals("[")) {
						d++;
					} else if (x.equals(")") || x.equals("]")) {
						d--;
					} else if (x.equals(",") && d == 0) {
						args.add(new int[] {st, k - 1});
						st = k + 1;
					}
				}
				args.add(new int[] {st, close - 1});
				Node leaf = leafAt(root, ti);
				Node outer = null;
				List<Node> path = new ArrayList<>();
				for (Node nd = leaf; nd != null; nd = nd.parent) {
					path.add(nd);
					if (isControl(nd)) {
						boolean inHeader = nd.ho >= 0 && ti > nd.ho && ti < nd.hc;
						if (inHeader && nd.type == IF) {
							continue; // an if's condition runs before the branch
						}
						outer = nd;
					}
				}
				if (outer == null) {
					continue;
				}
				String what = fn.name + ": " + this.src.substring(tk.s, Math.min(toks[close].e, tk.s + 70));
				String samplerName = null;
				String samplerType = null;
				if (isTex) {
					if (args.size() < 2 || args.get(0)[0] != args.get(0)[1]) {
						res.kept++;
						continue;
					}
					samplerName = toks[args.get(0)[0]].t;
					samplerType = this.samplers.get(samplerName);
					if (samplerType == null) {
						res.kept++;
						res.notes.add("kept (not a sampler uniform) " + what);
						continue;
					}
					if (singleLevel.test(samplerName)) {
						edits.add(new Edit(tk.s, toks[close].e,
							"textureLod(" + samplerName + ", " + this.text(args.get(1)[0], args.get(1)[1]) + ", 0.0)"));
						res.lod0++;
						continue;
					}
					if (args.size() != 2 || !(samplerType.equals("sampler2D") || samplerType.equals("sampler2DShadow")
						|| samplerType.equals("sampler3D") || samplerType.equals("samplerCube"))) {
						res.kept++;
						res.notes.add("kept (form not handled) " + what);
						continue;
					}
				}
				int[] expr = isTex ? args.get(1) : args.get(0);
				this.fail = null;
				this.approx = false;
				this.callToken = ti;
				this.chain = path;
				this.region = outer;
				String hx = this.substitute(expr[0], expr[1], 0);
				if (this.fail != null || hx.length() > 1500) {
					res.kept++;
					res.notes.add("kept (" + (this.fail != null ? this.fail : "too long") + ") " + what);
					continue;
				}
				if (this.approx) {
					res.notes.add("first-value gradient: " + what);
				}
				String key = outer.a + "|" + tk.t + "|" + hx + "|" + (isTex ? samplerType : "");
				if (isTex) {
					String gt = samplerType.equals("sampler3D") || samplerType.equals("samplerCube") ? "vec3" : "vec2";
					String he = samplerType.equals("sampler2DShadow") ? "(" + hx + ").xy" : hx;
					String nm = shared.get(key);
					if (nm == null) {
						nm = "iris_g" + (counter++);
						shared.put(key, nm);
						int at = toks[outer.a].s;
						edits.add(new Edit(at, at, gt + " " + nm + "x = dFdx(" + he + "); " + gt + " " + nm + "y = dFdy(" + he + "); "));
					}
					edits.add(new Edit(tk.s, toks[close].e,
						"textureGrad(" + samplerName + ", " + this.text(expr[0], expr[1]) + ", " + nm + "x, " + nm + "y)"));
					res.hoisted++;
				} else {
					Tok last = toks[expr[1]];
					String ty = null;
					if (expr[1] > expr[0] && toks[expr[1] - 1].t.equals(".") && isSwizzle(last.t)) {
						ty = last.t.length() == 1 ? "float" : "vec" + last.t.length();
					} else if (expr[0] == expr[1] && last.id) {
						ty = fn.params.get(last.t);
						if (ty == null) {
							ty = this.globalTypes.get(last.t);
						}
					}
					if (ty == null) {
						res.kept++;
						res.notes.add("kept (type unknown) " + what);
						continue;
					}
					String nm = shared.get(key);
					if (nm == null) {
						nm = "iris_d" + (counter++);
						shared.put(key, nm);
						int at = toks[outer.a].s;
						edits.add(new Edit(at, at, ty + " " + nm + " = " + tk.t + "(" + hx + "); "));
					}
					edits.add(new Edit(tk.s, toks[close].e, nm));
					res.hoisted++;
				}
			}
		}
		if (edits.isEmpty()) {
			return;
		}
		// Drop replacements nested inside another replacement, then apply from the end
		List<Edit> reps = new ArrayList<>();
		for (int i = 0; i < edits.size(); i++) {
			edits.get(i).index = i;
			if (edits.get(i).b > edits.get(i).a) {
				reps.add(edits.get(i));
			}
		}
		reps.sort((x, y) -> Integer.compare(x.a, y.a));
		Set<Edit> drop = new HashSet<>();
		for (int r = 1; r < reps.size(); r++) {
			if (reps.get(r).a < reps.get(r - 1).b) {
				drop.add(reps.get(r));
				reps.set(r, reps.get(r - 1));
			}
		}
		List<Edit> order = new ArrayList<>();
		for (Edit e : edits) {
			if (!drop.contains(e)) {
				order.add(e);
			}
		}
		order.sort((x, y) -> y.a != x.a ? Integer.compare(y.a, x.a) : Integer.compare(y.index, x.index));
		StringBuilder out = new StringBuilder(this.src);
		for (Edit e : order) {
			out.replace(e.a, e.b, e.ins);
		}
		res.source = out.toString();
	}
}
