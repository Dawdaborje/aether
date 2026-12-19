<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import { formatDateTime } from '$lib/approvals/when';
	import { timeAgo } from '$lib/notifications/time';
	import { m } from '$lib/paraglide/messages';
	import { approvalsApi, type ApprovalRequest } from './api';
	import { onApprovals } from './approvalsStore.svelte';
	import ApprovalActions from './ApprovalActions.svelte';
	import StateBadge from './StateBadge.svelte';

	let {
		plugin,
		model,
		id,
		version = 0
	}: {
		plugin: string;
		model: string;
		/** The record's key (the id without its table). */
		id: string;
		/** Goes up when the page saved or changed the record, which may open or end a request. */
		version?: number;
	} = $props();

	let requests = $state<ApprovalRequest[]>([]);
	let askable = $state<{ name: string; label: string }[]>([]);
	let failure = $state<string | null>(null);
	let working = $state(false);

	let latest = 0;
	async function load(): Promise<void> {
		const current = ++latest;
		const answer = await approvalsApi.ofRecord(plugin, model, id);
		if (current !== latest) return;
		// A record this person may not read, or one that is gone, shows no panel rather than an error.
		requests = answer.data?.requests ?? [];
		askable = answer.data?.askable ?? [];
	}

	$effect(() => {
		void version;
		void load();
	});
	$effect(() =>
		onApprovals(
			() => void load(),
			(event) =>
				event?.plugin === plugin &&
				event.model === model &&
				event.id.slice(event.id.indexOf(':') + 1).replace(/[⟨⟩`]/g, '') === id
		)
	);

	async function ask(transition: string): Promise<void> {
		if (working) return;
		working = true;
		const answer = await approvalsApi.ask(plugin, model, id, transition);
		working = false;
		failure = answer.error;
		await load();
	}

	const waiting = $derived(requests.filter((r) => r.state === 'open' || r.state === 'stuck'));
	// With nothing waiting, the last request says how it ended.
	const shown = $derived(waiting.length > 0 ? waiting : requests.slice(0, 1));
	const earlier = $derived(requests.filter((request) => !shown.includes(request)));
</script>

{#snippet details(request: ApprovalRequest)}
	<div class="space-y-3 px-4 py-3" data-testid="approval-request">
		<div class="flex flex-wrap items-center gap-2">
			<span class="text-sm font-medium">{request.label}</span>
			<StateBadge state={request.state} />
			{#if request.deadline && request.state === 'open'}
				<span class="text-xs text-muted-foreground"
					>{m.approvals_due({ when: formatDateTime(request.deadline) })}</span
				>
			{/if}
		</div>
		<p class="text-xs text-muted-foreground">
			{m.approvals_asked_by({ name: request.requester.name, when: timeAgo(request.created_at) })}
		</p>
		{#if request.reason}<p class="text-sm whitespace-pre-wrap">{request.reason}</p>{/if}
		<ol class="space-y-2">
			{#each request.steps as step, index (index)}
				{@const current = index === request.step && request.state === 'open'}
				<li
					class="border-l-2 pl-3 text-sm {current ? 'border-primary' : 'border-border'}"
					aria-current={current ? 'step' : undefined}
				>
					<p class={current ? 'font-medium' : ''}>
						{m.approvals_step({
							number: index + 1,
							total: request.steps.length,
							name: step.name
						})}
						<span class="font-normal text-muted-foreground"
							>· {m.approvals_needed({
								given: step.answers.filter((a) => !a.void && a.decision === 'approve').length,
								min: step.min
							})}</span
						>
					</p>
					<ul class="space-y-1 text-muted-foreground">
						{#each step.answers as answer, n (n)}
							<li class={answer.void ? 'line-through' : ''}>
								<span class="text-foreground"
									>{answer.decision === 'approve'
										? m.approvals_gave({ name: answer.person.name })
										: m.approvals_refused({ name: answer.person.name })}</span
								>
								{#if answer.delegated_from}{m.approvals_for({
										name: answer.delegated_from.name
									})}{/if}
								<time datetime={answer.at} title={formatDateTime(answer.at)}
									>{timeAgo(answer.at)}</time
								>
								{#if answer.self_approved}({m.approvals_self()}){/if}
								{#if answer.void}({m.approvals_void()}){/if}
								{#if answer.reason}<span class="block whitespace-pre-wrap">{answer.reason}</span
									>{/if}
							</li>
						{/each}
						{#if current && request.waiting_on.length > 0}
							<li>
								{m.approvals_waiting_on({
									names: request.waiting_on.map((person) => person.name).join(', ')
								})}
							</li>
						{/if}
					</ul>
				</li>
			{/each}
		</ol>
		<ApprovalActions {request} onchange={() => void load()} />
	</div>
{/snippet}

{#if requests.length > 0 || askable.length > 0}
	<section
		class="mt-8 w-full divide-y rounded-lg border bg-card text-card-foreground"
		aria-label={m.approvals_panel()}
		data-testid="approval-panel"
	>
		<h2 class="px-4 py-3 text-sm font-semibold">{m.approvals_panel()}</h2>
		{#each shown as request (request.id)}{@render details(request)}{/each}
		{#if askable.length > 0}
			<div class="flex flex-wrap gap-2 px-4 py-3">
				{#each askable as move (move.name)}
					<Button size="sm" variant="outline" disabled={working} onclick={() => ask(move.name)}
						>{m.approvals_ask({ label: move.label })}</Button
					>
				{/each}
			</div>
		{/if}
		{#if failure}<p class="px-4 py-3 text-sm text-destructive" role="alert">{failure}</p>{/if}
		{#if earlier.length > 0}
			<details>
				<summary class="cursor-pointer px-4 py-3 text-sm text-muted-foreground"
					>{m.approvals_earlier()} ({earlier.length})</summary
				>
				<div class="divide-y border-t">
					{#each earlier as request (request.id)}{@render details(request)}{/each}
				</div>
			</details>
		{/if}
	</section>
{/if}
