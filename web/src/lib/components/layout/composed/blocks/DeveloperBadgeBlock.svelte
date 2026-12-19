<script lang="ts">
	import { authSession } from '$lib/auth/session.svelte';
</script>

<span
	class="rounded-md border border-region-border px-2 py-0.5 text-xs font-medium text-region-muted-foreground"
	>{authSession.isSuperUser ? 'Super user' : 'Developer'}</span
>
