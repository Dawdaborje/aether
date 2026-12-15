---
title: "Passkeys and trusted browsers"
description: "Sign in with your fingerprint, face or security key, and skip the code on a browser you trust."
section: guide
status: stable
order: 70
---
# Passkeys and trusted browsers

Both are about the second step of signing in: proving it is you after, or instead of, your password.

## Passkeys

A passkey is kept by your device or security key. You unlock it with a fingerprint, face or PIN, and nothing has to be
typed.

**Add one**

1. Open your profile and find **Two-step sign-in**.
2. Under **Passkeys**, type a name you will recognise, such as *Work laptop*.
3. Choose **Add a passkey** and follow your browser's prompt.

If it is your first second step, you are shown recovery codes. Save them: they are shown once, each works one time, and
they are how you get in if you lose the device.

If you already have a second step, you must have used it in the last five minutes; you may be asked for it first.

**Use it**

- On the sign-in page, **Sign in with a passkey** signs you in without a password.
- After your password, **Use your passkey** replaces the code.
- When Aether asks you to confirm a sensitive action, you can use it there too.

**Remove one:** choose **Remove** next to it. If your organization requires a second step and you have no authenticator
app, you cannot remove your last one. Remove the passkey of a lost device as soon as you can.

A passkey works only at the web address it was made on. If you reach Aether at another address, add one there.

If your organization requires a second step and you have none yet, sign-in asks you to set up an authenticator app.
Add your passkeys afterwards from your profile.

## Trusted browsers

If your organization allows it, the code screen shows **Don't ask on this browser for _N_ days**. Tick it before you
enter your code or use your passkey, and that browser signs you in with your password alone until the days are over.

Sensitive actions still ask for your second step.

Use it only on a device that is yours. To undo it, choose **Forget them** on your profile, which forgets every trusted
browser. Changing your password, authenticator app or passkeys does the same.

## For administrators

Trusted browsers are off until you set `auth.mfa.remember_days` (1 to 90) in Settings. The rest of the sign-in policy
is in [Auth hardening](architecture/auth_hardening.md#policy).
