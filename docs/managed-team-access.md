# Use Agent Manager for Workboard

This option requires coordinated source builds of this product and Agent Manager. For an unmanaged installation, leave the profile and marker absent and follow the normal sign-in instructions.

## Enable managed sign-in

1. Provision the local identities and roles before switching. Use a loopback listener and set `--human-origin` to the exact HTTPS origin. Map each subject to an existing enabled human account. The assigned Workboard role still determines access to tasks, commands and account administration. Local enrollment and the password form are unavailable after cutover.
2. Follow `docs/managed-products.md` in the Agent Manager source tree. Use a dedicated HTTPS hostname and a private backend. Register the exact callback at `/auth/manager/callback` and grant **Member** on the corresponding application in Manager. Keep each application's browser cookies and client secret separate.
3. Stop the service and put the private `manager-auth.json` profile in the directory selected by `--human-auth-dir`. Set file permissions to 0600 and use the account that runs the service. Set the profile's issuer to the Manager audience and map immutable Manager account IDs to the exact local names. Restart the service.
4. Open `/human` on the product hostname and choose **Sign in with Agent Manager**. Check the destination before approving. Verify both permitted and denied actions. Sign out of Manager and confirm that the next protected request loses access.

## Operate and recover

The product keeps a `manager-auth.required` marker in the same directory. Preserve it when rotating the secret. If the profile is missing or Manager cannot validate a session, restore the profile or connection. A managed outage must not switch the installation back to local login.

To return to unmanaged operation, stop the service, revoke its application grants and remove the registration in Manager. Validate local recovery access and invalidate prior sessions. Remove both private profile and marker under host administration, restore local login settings and verify locally before enabling access.
