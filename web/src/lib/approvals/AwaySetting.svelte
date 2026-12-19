<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import { DatePicker } from '$lib/components/ui/date-picker';
	import { Label } from '$lib/components/ui/label';
	import type { Answer, Person } from '$lib/chatter/api';
	import { m } from '$lib/paraglide/messages';
	import { approvalsApi, type Away } from './api';
	import PersonPicker from './PersonPicker.svelte';
	import { formatDateTime } from './when';

	const id = $props.id();
	let away = $state<Away | null | undefined>(undefined);
	let person = $state<Person | null>(null);
	let until = $state('');
	let tried = $state(false);
	let working = $state(false);
	let failure = $state<string | null>(null);

	/** What the picker holds is this person's own clock; the server wants the moment. */
	const moment = $derived(until ? new Date(until) : null);
	const late = $derived(!moment || !(moment.getTime() > Date.now()));

	async function load(): Promise<void> {
		const answer = await approvalsApi.away();
		failure = answer.error;
		away = answer.data?.away;
	}
	$effect(() => void load());

	async function run(work: () => Promise<Answer<unknown>>): Promise<void> {
		working = true;
		const answer = await work();
		working = false;
		failure = answer.error;
		if (!answer.ok) return;
		person = null;
		until = '';
		tried = false;
		await load();
	}

	function save(event: SubmitEvent): void {
		event.preventDefault();
		tried = true;
		if (working || !person || !moment || late) return;
		const [to, at] = [person.actor, moment.toISOString()];
		void run(() => approvalsApi.setAway(to, at));
	}
</script>

<section class="space-y-3 rounded-lg border border-border p-4" data-testid="approvals-away">
	<h2 class="text-sm font-medium">{m.approvals_away_title()}</h2>
	{#if away}
		<p class="text-sm">
			{m.approvals_away_now({ name: away.name, until: formatDateTime(away.until) })}
		</p>
		<Button variant="outline" disabled={working} onclick={() => run(approvalsApi.back)}
			>{m.approvals_away_back()}</Button
		>
	{:else if away === null}
		<p class="text-xs text-muted-foreground">{m.approvals_away_text()}</p>
		<form class="space-y-3" onsubmit={save} novalidate>
			<PersonPicker bind:value={person} invalid={tried && !person} />
			<div class="space-y-1.5">
				<Label for="{id}-until">{m.approvals_away_until()}</Label>
				<DatePicker id="{id}-until" type="datetime" bind:value={until} />
				{#if tried && late}
					<p class="text-sm text-destructive" role="alert">{m.approvals_away_until_required()}</p>
				{/if}
			</div>
			<Button type="submit" variant="outline" disabled={working}>{m.approvals_away_save()}</Button>
		</form>
	{/if}
	{#if failure}<p class="text-sm text-destructive" role="alert">{failure}</p>{/if}
</section>
