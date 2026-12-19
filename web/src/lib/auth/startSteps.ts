/**
 * The steps of starting something new. The server sends them (from its start cards and the plugins' `[setup]`), so
 * nothing here knows about businesses or apps. The server checks the answers again.
 */
export type When = { field: string; any: string[] };

export type StepOption = { id: string; label: string; words?: string | null; icon?: string | null };

export type StepField = {
	id: string;
	label: string;
	help?: string | null;
	type: 'text' | 'long_text' | 'number' | 'switch' | 'choice' | 'choices';
	required: boolean;
	default?: unknown;
	options?: StepOption[];
	when?: When | null;
	/** Choosing an option answers other questions too: option, question, answer. */
	sets?: Record<string, Record<string, unknown>>;
};

export type StartStep = {
	id: string;
	title: string;
	words: string;
	when?: When | null;
	fields: StepField[];
};

export type StartFlow = { submit: string; steps: StartStep[] };
export type Answers = Record<string, unknown>;

const blank = (answer: unknown) =>
	answer === undefined ||
	answer === null ||
	answer === false ||
	(typeof answer === 'string' && !answer.trim()) ||
	(Array.isArray(answer) && !answer.length);

function asked(when: When | null | undefined, given: Answers): boolean {
	if (!when) return true;
	const answer = given[when.field];
	const all = Array.isArray(answer) ? answer : answer === undefined ? [] : [answer];
	return all.some((one) => when.any.includes(String(one)));
}

/** What to ask with these answers, and the answers that count: one to a question that is not asked does not. */
export function follow(
	steps: StartStep[],
	answers: Answers
): { steps: StartStep[]; given: Answers } {
	const given: Answers = {};
	const shown: StartStep[] = [];
	for (const step of steps) {
		if (!asked(step.when, given)) continue;
		const fields = step.fields.filter((field) => {
			if (!asked(field.when, given)) return false;
			const answer = answers[field.id];
			if (field.type === 'switch' || !blank(answer)) given[field.id] = answer ?? false;
			else if (field.type === 'choices') given[field.id] = [];
			return true;
		});
		if (fields.length) shown.push({ ...step, fields });
	}
	return { steps: shown, given };
}

export function firstAnswers(steps: StartStep[]): Answers {
	const answers: Answers = {};
	for (const { id, default: first } of steps.flatMap((step) => step.fields))
		if (first !== undefined && first !== null) answers[id] = first;
	return answers;
}

/** Answer one question, and the others its option settles. */
export function choose(answers: Answers, field: StepField, value: unknown): Answers {
	return { ...answers, [field.id]: value, ...field.sets?.[String(value)] };
}

export const complete = (step: StartStep, answers: Answers) =>
	step.fields.every((field) => !field.required || !blank(answers[field.id]));
