import { readFileSync } from 'node:fs';
import ts from 'typescript';
import { describe, expect, it } from 'vite-plus/test';

const source = readFileSync('static/lite.js', 'utf8');

describe('lite.js', () => {
	it('uses only words an old browser knows, since nothing translates it', () => {
		const K = ts.SyntaxKind;
		const recent = new Set([
			K.ArrowFunction,
			K.TemplateExpression,
			K.NoSubstitutionTemplateLiteral,
			K.ClassDeclaration,
			K.SpreadElement,
			K.SpreadAssignment,
			K.ShorthandPropertyAssignment,
			K.MethodDeclaration,
			K.ComputedPropertyName,
			K.ObjectBindingPattern,
			K.ArrayBindingPattern,
			K.ForOfStatement,
			K.AwaitExpression,
			K.QuestionDotToken,
			K.QuestionQuestionToken,
			K.AsteriskAsteriskToken,
			K.PrivateIdentifier
		]);
		const found: string[] = [];
		const look = (node: ts.Node): void => {
			const block = ts.isVariableDeclarationList(node) && node.flags & ts.NodeFlags.BlockScoped;
			const catchAll = ts.isCatchClause(node) && !node.variableDeclaration;
			const usual = ts.isParameter(node) && (node.initializer || node.dotDotDotToken);
			if (recent.has(node.kind) || block || catchAll || usual) found.push(node.getText());
			ts.forEachChild(node, look);
		};
		look(ts.createSourceFile('lite.js', source, ts.ScriptTarget.Latest, true));
		expect(found).toEqual([]);
		// Functions and styles that came later than such a browser.
		expect(source).not.toMatch(
			/\b(fetch|Promise|URLSearchParams|Object\.(entries|values|fromEntries|hasOwn|assign))\b|\.(includes|flatMap|append|replaceWith|remove)\(|[;{](gap|inset):|color-mix|:is\(/
		);
	});

	it('takes the place of the app in an old browser only', () => {
		const page = readFileSync('src/app.html', 'utf8');
		const check = page.indexOf('window.CSSLayerBlockRule');
		expect(check).toBeGreaterThan(0);
		expect(check).toBeLessThan(page.indexOf('%sveltekit.head%'));
	});
});
