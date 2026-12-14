-- The plugin that made a subscription with webhooks::subscribe; none for an administrator's.
DEFINE FIELD IF NOT EXISTS plugin ON TABLE webhook_subscriptions TYPE option<string | NONE>;
