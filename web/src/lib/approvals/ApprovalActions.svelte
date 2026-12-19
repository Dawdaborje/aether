<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import * as Dialog from '$lib/components/ui/dialog';
	import { Label } from '$lib/components/ui/label';
	import { Textarea } from '$lib/components/ui/textarea';
	import type { Answer, Person } from '$lib/chatter/api';
	import { m } from '$lib/paraglide/messages';
	import { approvalsApi, type ApprovalRequest } from './api';
	import PersonPicker from './PersonPicker.svelte';

	let {
		request,
		onchange
	}: {
		request: ApprovalRequest;
		/** Something was done, or refused because the request had moved on: read it again. */
		onchange: () => void;
	} = $props();

	const id = $props.id();
	let asking = $state<'reject' | 'withdraw' | 'delegate' | null>(null);
	let reason = $state('');
	let person = $state<Person | null>(null);
	let missing = $state(false);
	let working = $state(false);
	let failure = $state<string | null>(null);

	const texts = $derived(
		asking === 'reject'
			? [m.approvals_reject_title(), m.approvals_reject_text(), m.approvals_reject()]
			: asking === 'withdraw'
				? [m.approvals_withdraw_title(), m.approvals_withdraw_text(), m.approvals_withdraw()]
				: [m.approvals_delegate_title(), m.approvals_delegate_text(), m.approvals_delegate()]
	);

	function ask(what: 'reject' | 'withdraw' | 'delegate'): void {
		reason = '';
		person = null;
		missing = false;
		failure = null;
		asking = what;
	}

	async function run(work: () => Promise<Answer<unknown>>): Promise<void> {
		if (working) return;
		working = true;
		failure = null;
		const answer = await work();
		working = false;
		if (answer.ok) asking = null;
		else failure = answer.error;
		if (answer.ok || answer.status === 409) onchange();
	}

	function confirm(event: SubmitEvent): void {
		event.preventDefault();
		const why = reason.trim();
		missing = asking === 'delegate' ? !person : asking === 'reject' && !why;
		if (missing) return;
		if (asking === 'reject') void run(() => approvalsApi.answer(request, 'reject', why));
		else if (asking === 'withdraw')
			void run(() => approvalsApi.withdraw(request.id, why || undefined));
		else if (person) {
			const to = person.actor;
			void run(() => approvalsApi.delegate(request.id, to));
		}
	}
</script>

<div class="flex flex-wrap gap-2">
	{#if request.can.answer}
		<Button
			size="sm"
			disabled={working}
			onclick={() => run(() => approvalsApi.answer(request, 'approve'))}
			>{m.approvals_approve()}</Button
		>
		<Button size="sm" variant="outline" disabled={working} onclick={() => ask('reject')}
			>{m.approvals_reject()}</Button
		>
	{/if}
	{#if request.can.delegate}
		<Button size="sm" variant="ghost" disabled={working} onclick={() => ask('delegate')}
			>{m.approvals_delegate()}</Button
		>
	{/if}
	{#if request.can.withdraw}
		<Button size="sm" variant="ghost" disabled={working} onclick={() => ask('withdraw')}
			>{m.approvals_withdraw()}</Button
		>
	{/if}
	{#if request.can.recheck}
		<Button
			size="sm"
			variant="ghost"
			disabled={working}
			onclick={() => run(() => approvalsApi.recheck(request.id))}>{m.approvals_recheck()}</Button
		>
	{/if}
</div>
{#if failure && !asking}<p class="mt-2 text-sm text-destructive" role="alert">{failure}</p>{/if}

<Dialog.Root open={asking !== null} onOpenChange={(open) => !open && (asking = null)}>
	<Dialog.Content class="sm:max-w-lg">
		<Dialog.Header>
			<Dialog.Title>{texts[0]}</Dialog.Title>
			<Dialog.Description>{texts[1]}</Dialog.Description>
		</Dialog.Header>
		<form class="space-y-4 pb-4" onsubmit={confirm} novalidate>
			{#if asking === 'delegate'}
				<PersonPicker bind:value={person} invalid={missing && !person} />
			{:else}
				<div class="space-y-1.5">
					<Label for="{id}-reason"
						>{asking === 'reject' ? m.approvals_reason() : m.approvals_reason_optional()}</Label
					>
					<Textarea
						id="{id}-reason"
						bind:value={reason}
						rows={3}
						required={asking === 'reject'}
						aria-invalid={missing}
						aria-describedby={missing ? `${id}-error` : undefined}
					/>
					{#if missing}
						<p id="{id}-error" class="text-sm text-destructive" role="alert">
							{m.approvals_reason_required()}
						</p>
					{/if}
				</div>
			{/if}
			{#if failure}<p class="text-sm text-destructive" role="alert">{failure}</p>{/if}
			<div class="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
				<Button type="button" variant="outline" onclick={() => (asking = null)}
					>{m.approvals_cancel()}</Button
				>
				<Button
					type="submit"
					variant={asking === 'reject' ? 'destructive' : 'default'}
					disabled={working}>{texts[2]}</Button
				>
			</div>
		</form>
	</Dialog.Content>
</Dialog.Root>
