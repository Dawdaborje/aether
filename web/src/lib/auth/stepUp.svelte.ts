/**
 * Step-up: the server refused an action until the person gives their second factor again (`apiFetch` asks here and
 * repeats the request). One `StepUpDialog`, mounted in the root layout, shows the question.
 */

/** `step_up`: enter a code. `enroll`: there is no factor to enter a code from yet. */
export type StepUpNeed = 'step_up' | 'enroll';

class StepUpState {
	pending = $state<StepUpNeed | null>(null);
	#waiting: ((done: boolean) => void)[] = [];

	/** Resolves `true` once the factor was accepted. Requests refused while the dialog is open share its answer. */
	ask(need: StepUpNeed): Promise<boolean> {
		this.pending ??= need;
		return new Promise((resolve) => this.#waiting.push(resolve));
	}

	answer(done: boolean) {
		this.pending = null;
		for (const resolve of this.#waiting.splice(0)) resolve(done);
	}
}

export const stepUpState = new StepUpState();

export const requestStepUp = (need: StepUpNeed): Promise<boolean> => stepUpState.ask(need);
