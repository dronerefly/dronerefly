// Reads the options of the packages from their type definitions, those they are published with, so the
// tables of the docs say what the code does: the comment of each member, its type, its default.

import ts from "typescript";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

// From the site's folder, where astro runs: the module itself moves once bundled
const FILES = {
  "flight-views": "../crates/dronerefly-flight-views-js/js/index.d.ts",
  "flight-log": "../crates/dronerefly-flight-log-js/js/index.d.ts",
} as const;
export type Package = keyof typeof FILES;

export interface Member {
  /** With the path of the object it is in: "hud.legend" */
  name: string;
  type: string;
  optional: boolean;
  default: string | null;
  doc: string;
}

const sources = new Map<Package, ts.SourceFile>();

function source(pkg: Package) {
  let file = sources.get(pkg);
  if (!file) {
    const path = resolve(FILES[pkg]);
    file = ts.createSourceFile(path, readFileSync(path, "utf8"), ts.ScriptTarget.Latest, true);
    sources.set(pkg, file);
  }
  return file;
}

/** An interface or a type alias of the file, by name */
function declaration(file: ts.SourceFile, name: string) {
  return file.statements.find(
    (node): node is ts.InterfaceDeclaration | ts.TypeAliasDeclaration =>
      (ts.isInterfaceDeclaration(node) || ts.isTypeAliasDeclaration(node)) && node.name.text === name,
  );
}

function docOf(node: ts.Node) {
  return ts
    .getJSDocCommentsAndTags(node)
    .map((doc) => (typeof doc.comment === "string" ? doc.comment : ""))
    .join(" ")
    .replace(/\s+/g, " ")
    .trim();
}

/** What the comment says is the default: "False by default", "\"free\" by default" */
function defaultOf(doc: string) {
  const match = doc.match(/(\S+) by default/);
  if (!match) return null;
  const word = match[1].replace(/,$/, "");
  return /^(true|false|null)$/i.test(word) ? word.toLowerCase() : word;
}

/** A type as written, with the unions of strings it names spelled out */
function typeText(file: ts.SourceFile, node: ts.TypeNode): string {
  if (ts.isTypeReferenceNode(node) && ts.isIdentifier(node.typeName)) {
    const target = declaration(file, node.typeName.text);
    if (target && ts.isTypeAliasDeclaration(target) && ts.isUnionTypeNode(target.type)) {
      const literals = target.type.types.every((t) => ts.isLiteralTypeNode(t));
      if (literals) return target.type.getText(file).replace(/\s+/g, " ").replace(/^\| /, "");
    }
  }
  return node.getText(file).replace(/\s+/g, " ");
}

/** The object types a member's type names, to list their own members under it */
function objectsIn(file: ts.SourceFile, node: ts.TypeNode): ts.NodeArray<ts.TypeElement> | null {
  const of = (n: ts.TypeNode): ts.NodeArray<ts.TypeElement> | null => {
    if (ts.isTypeLiteralNode(n)) return n.members;
    if (ts.isTypeReferenceNode(n) && ts.isIdentifier(n.typeName)) {
      const target = declaration(file, n.typeName.text);
      if (target && ts.isInterfaceDeclaration(target)) return target.members;
      if (target && ts.isTypeAliasDeclaration(target)) return of(target.type);
    }
    if (ts.isUnionTypeNode(n)) {
      for (const t of n.types) {
        const members = of(t);
        if (members) return members;
      }
    }
    return null;
  };
  return of(node);
}

function membersOf(file: ts.SourceFile, elements: ts.NodeArray<ts.TypeElement>, prefix: string, depth: number): Member[] {
  return elements.flatMap((element) => {
    if (!ts.isPropertySignature(element) || !element.type) return [];
    const name = `${prefix}${element.name.getText(file)}`;
    const doc = docOf(element);
    const member: Member = {
      name,
      type: typeText(file, element.type),
      optional: !!element.questionToken,
      default: defaultOf(doc),
      doc,
    };
    const inner = depth < 1 ? objectsIn(file, element.type) : null;
    return [member, ...(inner ? membersOf(file, inner, `${name}.`, depth + 1) : [])];
  });
}

/** The members of an interface, and those of the objects in it, one level down */
export function members(pkg: Package, name: string): Member[] {
  const file = source(pkg);
  const target = declaration(file, name);
  if (!target) throw new Error(`${name}: not in the types of @dronerefly/${pkg}`);
  const elements = ts.isInterfaceDeclaration(target) ? target.members : objectsIn(file, target.type);
  if (!elements) throw new Error(`${name}: not an object type`);
  return membersOf(file, elements, "", 0);
}
