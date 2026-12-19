<script lang="ts">
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { createInvitation, fetchInvitations, revokeInvitation } from '$lib/auth/signUp';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { errorMessage } from '$lib/errors/report';
	import type { OrgRole } from '$lib/org/api';

	/** Invitation codes: people make their own account, or add this organization to the one they have. */
	let { db, roles }: { db: string; roles: OrgRole[] } = $props();

	const client = useQueryClient();
	const key = $derived(['org', db, 'invitations']);
	const query = createQuery(() => ({ queryKey: key, queryFn: () => fetchInvitations(db), retry: false }));
	const refresh = () => client.invalidateQueries({ queryKey: key });
	const make = createMutation(() => ({
		mutationFn: (input: { email?: string; role?: string }) => createInvitation(db, input),
		onSuccess: refresh
	}));
	const revoke = createMutation(() => ({
		mutationFn: (id: string) => revokeInvitation(db, id),
		onSuccess: refresh
	}));

	let email = $state('');
	let role = $state('');
	let copied = $state(false);
	const failure = $derived(make.error ?? revoke.error);

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		copied = false;
		try {
			await make.mutateAsync({ email: email.trim() || undefined, role: role || undefined });
			email = '';
			role = '';
		} catch {
			// Shown below.
		}
	}

	async function copy(text: string) {
		await navigator.clipboard.writeText(text).then(
			() => (copied = true),
			() => {}
		);
	}
</script>

{#if query.data?.enabled}
	<section class="space-y-3 rounded-md border border-border bg-card p-4" aria-labelledby="invitations">
		<div>
			<h3 id="invitations" class="text-sm font-semibold">Invitations</h3>
			<p class="text-sm text-muted-foreground">
				A code works once, for 7 days. The person makes their own account, or uses the one they have.
			</p>
		</div>
		<form class="flex flex-wrap items-end gap-2" onsubmit={submit}>
			<label class="min-w-[14rem] flex-1 space-y-1 text-sm">
				<span class="text-muted-foreground">Email (empty: anyone with the code)</span>
				<Input type="email" bind:value={email} autocomplete="off" />
			</label>
			<label class="space-y-1 text-sm">
				<span class="block text-muted-foreground">Role</span>
				<NativeSelect bind:value={role}>
					<NativeSelectOption value="">No role</NativeSelectOption>
					{#each roles as option (option.name)}
						<NativeSelectOption value={option.name}>{option.label}</NativeSelectOption>
					{/each}
				</NativeSelect>
			</label>
			<Button type="submit" size="sm" disabled={make.isPending}>Make invitation</Button>
		</form>
		{#if failure}
			<p class="text-sm text-destructive" role="alert">
				{errorMessage(failure, 'The invitation could not be changed.')}
			</p>
		{/if}
		{#if make.data}
			<div class="space-y-2 rounded-md border border-border bg-muted/40 p-3 text-sm" role="status">
				<p>
					{make.data.email_sent
						? 'Sent by email. You can also pass it on yourself:'
						: make.data.email_error
							? `The email was not sent (${make.data.email_error}). Pass it on yourself:`
							: 'Pass it on yourself. It is shown only now:'}
				</p>
				<p class="font-mono text-base">{make.data.code}</p>
				<p class="font-mono text-xs break-all">{make.data.url}</p>
				<Button size="sm" variant="outline" onclick={() => copy(make.data!.url)}>
					{copied ? 'Copied' : 'Copy link'}
				</Button>
			</div>
		{/if}
		{#if query.data.invitations.length}
			<ul class="divide-y divide-border text-sm">
				{#each query.data.invitations as invitation (invitation.id)}
					<li class="flex flex-wrap items-center justify-between gap-2 py-2">
						<span>
							{invitation.email ?? 'Anyone with the code'}
							<span class="text-muted-foreground">
								· {invitation.role_label ?? 'no role'} · until {new Date(
									invitation.expires_at
								).toLocaleDateString()}
							</span>
						</span>
						<Button
							size="sm"
							variant="outline"
							disabled={revoke.isPending}
							aria-label="Withdraw the invitation for {invitation.email ?? 'anyone with the code'}"
							onclick={() => revoke.mutate(invitation.id)}>Withdraw</Button
						>
					</li>
				{/each}
			</ul>
		{/if}
	</section>
{/if}
