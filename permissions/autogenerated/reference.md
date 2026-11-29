## Default Permission

Default permissions for tauri-plugin-hub (device identity, hub heartbeat, licensing, and local state).

#### This default permission set includes the following:

- `allow-bootstrap`
- `allow-get-workstation-id`
- `allow-send-heartbeat`
- `allow-get-state`
- `allow-activate-license`
- `allow-deactivate-license`

## Permission Table

<table>
<tr>
<th>Identifier</th>
<th>Description</th>
</tr>


<tr>
<td>

`hub:allow-activate-license`

</td>
<td>

Enables the activate_license command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:deny-activate-license`

</td>
<td>

Denies the activate_license command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:allow-bootstrap`

</td>
<td>

Enables the bootstrap command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:deny-bootstrap`

</td>
<td>

Denies the bootstrap command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:allow-clear-cache`

</td>
<td>

Enables the clear_cache command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:deny-clear-cache`

</td>
<td>

Denies the clear_cache command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:allow-deactivate-license`

</td>
<td>

Enables the deactivate_license command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:deny-deactivate-license`

</td>
<td>

Denies the deactivate_license command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:allow-get-state`

</td>
<td>

Enables the get_state command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:deny-get-state`

</td>
<td>

Denies the get_state command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:allow-get-workstation-id`

</td>
<td>

Enables the get_workstation_id command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:deny-get-workstation-id`

</td>
<td>

Denies the get_workstation_id command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:allow-send-heartbeat`

</td>
<td>

Enables the send_heartbeat command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:deny-send-heartbeat`

</td>
<td>

Denies the send_heartbeat command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:allow-set-local-block`

</td>
<td>

Enables the set_local_block command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:deny-set-local-block`

</td>
<td>

Denies the set_local_block command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`hub:dev-tools`

</td>
<td>

Optional developer/testing permissions for tauri-plugin-hub (local block simulation and cache reset). Do not enable in production capabilities.

</td>
</tr>
</table>
