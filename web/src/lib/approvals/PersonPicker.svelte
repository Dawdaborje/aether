<script lang="ts">
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { authSession } from '$lib/auth/session.svelte';
	import { chatterApi, type Person } from '$lib/chatter/api';
	import { m } from '$lib/paraglide/messages';

	/** Pick another member by name. The server looks names up, so a large organization works too. */
	let { value = $bindable(null), invalid = false }: { value?: Person | null; invalid?: boolean } =
		$props();

	const id = $props.id();
	let query = $state('');
	let people = $state<Person[] | null>(null);
	let latest = 0;

	async function search(text: string): Promise<void> {
		const current = ++latest;
		const answer = await chatterApi.people(text.trim());
		if (current !== latest) return;
		people = (answer.data?.people ?? []).filter(
			(person) => person.actor !== authSession.me?.user?.id
		);
	}

	$effect(() => {
		const text = query;
		const timer = setTimeout(() => void search(text), 200);
		return () => clearTimeout(timer);
	});
</script>

<div class="space-y-1.5">
	<Label for={id}>{m.approvals_person()}</Label>
	<Input
		{id}
		type="search"
		autocomplete="off"
		placeholder={m.approvals_person_search()}
		bind:value={query}
		aria-invalid={invalid}
		aria-describedby={invalid ? `${id}-error` : undefined}
	/>
	{#if invalid}
		<p id="{id}-error" class="text-sm text-destructive" role="alert">
			{m.approvals_person_required()}
		</p>
	{/if}
	<div role="radiogroup" aria-label={m.approvals_person()} class="max-h-48 overflow-y-auto">
		{#each people ?? [] as person (person.actor)}
			<label
				class="flex min-h-10 cursor-pointer items-center gap-2 px-2 text-sm hover:bg-accent has-checked:bg-accent"
			>
				<input
					type="radio"
					name="{id}-person"
					checked={value?.actor === person.actor}
					onchange={() => (value = person)}
				/>
				{person.name}
			</label>
		{/each}
	</div>
	{#if people?.length === 0}
		<p class="text-sm text-muted-foreground" role="status">{m.approvals_person_none()}</p>
	{/if}
</div>
