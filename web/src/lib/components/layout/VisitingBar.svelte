<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';
</script>

<!-- A super user is inside an organization they are not a member of. -->
<div
	role="status"
	class="flex shrink-0 items-center justify-center gap-2 bg-warning px-4 py-1.5 text-center text-sm text-warning-foreground"
>
	<AppIcon name="shield-check" class="size-4 shrink-0" />
	<p>
		You are in <strong class="font-semibold">{orgStore.currentName ?? 'this organization'}</strong> as a
		super user, not as a member. The visit is in its audit log.
	</p>
</div>
