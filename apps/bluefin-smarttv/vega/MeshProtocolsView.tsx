import React, {useEffect, useState} from 'react';
import {Pressable, Text, TextInput, View} from 'react-native';
import type {MeshSnapshot} from './device-connect.mjs';
import {maxBlobCode, maxImportBytes} from './device-connect.mjs';
import {deviceLinks} from './DeviceConnectOwner';

type Palette = {background: string; panel: string; hover: string; text: string; muted: string; accent: string; line: string};
type Props = {
  state: MeshSnapshot;
  peers: string[];
  saved: {hash: string; filename: string} | null;
  ready: boolean;
  palette: Palette;
  clock: number;
  controller?: {protocols:(command:object)=>unknown;importText:(label:string,text:string)=>unknown;
    importFile?:(label:string,filename:string)=>unknown;saveBlob?:(hash:string)=>unknown};
};
const hex = (bytes: number[]) => bytes.map(byte => byte.toString(16).padStart(2, '0')).join('');

export function MeshProtocolsView({state, peers, saved, ready, palette, clock, controller}: Props) {
  const links=controller||deviceLinks;
  const [focused, setFocused] = useState('');
  const [members, setMembers] = useState<string[]>([]);
  const [groupLabel, setGroupLabel] = useState('');
  const [groupCode, setGroupCode] = useState('');
  const [visibleGroup, setVisibleGroup] = useState('');
  const [label, setLabel] = useState('');
  const [filename, setFilename] = useState('');
  const [text, setText] = useState('');
  const [recipient, setRecipient] = useState('');
  const [visibleGrant, setVisibleGrant] = useState('');
  const [receiveCode, setReceiveCode] = useState('');
  useEffect(() => {
    setMembers(current => current.filter(peer => peers.includes(peer)));
    if (!peers.includes(recipient)) setRecipient('');
  }, [peers.join(','), recipient]);

  const available = ready && state.running && !state.paused;
  const textStyle = {color: palette.text, fontSize: 18, marginVertical: 6};
  const fieldStyle = {color: palette.text, borderColor: palette.line, borderWidth: 2,
    minHeight: 52, marginVertical: 8, padding: 12};
  function button(id: string, title: string, action: () => unknown, disabled = false, selected = false) {
    return <Pressable key={id} accessibilityRole="button" accessibilityLabel={title}
      accessibilityState={{disabled, selected}} focusable disabled={disabled} onPress={action}
      onFocus={() => setFocused(id)} onBlur={() => setFocused(value => value === id ? '' : value)}
      style={{borderWidth: 3, borderColor: focused === id || selected ? palette.accent : palette.line,
        borderRadius: 10, backgroundColor: focused === id ? palette.hover : palette.panel,
        opacity: disabled ? 0.55 : 1, margin: 5, paddingHorizontal: 18, paddingVertical: 12}}>
      <Text style={{fontSize: 19, color: palette.text}}>{selected ? '✓ ' : ''}{title}</Text>
    </Pressable>;
  }
  function header(title: string) {
    return <Text accessibilityRole="header" style={{color: palette.text, fontSize: 24, marginTop: 20}}>{title}</Text>;
  }
  function toggleMember(peer: string) {
    setMembers(current => current.includes(peer) ? current.filter(value => value !== peer) : [...current, peer]);
  }
  function send(command: object) { void links.protocols(command); }

  return <View style={{marginTop: 14}}>
    {header('Mesh network')}
    <Text accessibilityLiveRegion="polite" style={textStyle}>
      {state.paused ? 'Paused' : state.starting ? 'Starting the protected network…' : state.running ? 'Active' : 'Waiting for a network route'}
    </Text>
    <Text style={{...textStyle, color: palette.muted}}>
      Linked devices stay separate from sharing permissions. Leaving this screen keeps the network active.
    </Text>
    {!!state.error && <Text accessibilityLiveRegion="polite" style={textStyle}>{state.error}</Text>}
    <View style={{flexDirection: 'row', flexWrap: 'wrap'}}>
      {button('mesh-refresh', 'Refresh mesh status', () => send({action: 'refresh'}), !ready)}
      {button('mesh-network', 'Retry network routes', () => send({action: 'networkChanged'}), !ready)}
      {button('mesh-pause', state.paused ? 'Resume mesh' : 'Pause mesh',
        () => send({action: state.paused ? 'resume' : 'pause'}), !ready)}
    </View>
    {state.status && <>
      <Text style={textStyle}>{state.status.owned_blobs} imported blobs · {state.status.cache_blobs} received blobs · {state.groups.length} approved groups</Text>
      {state.status.peers.map(peer => {
        const id = hex(peer.route.peer.endpoint_id);
        return <Text key={id} style={textStyle}>{id.slice(0, 16)}: {peer.phase}{peer.last_error ? ' — ' + peer.last_error : ''}</Text>;
      })}
    </>}
    {state.refresh_required && <Text style={textStyle}>An approved group reported a change. Refresh the affected content to check its current permission.</Text>}

    {header('Notification groups')}
    <Text style={{...textStyle, color: palette.muted}}>
      Choose every linked member explicitly. A group exchanges change notices; it does not give members access to files.
    </Text>
    <TextInput accessibilityLabel="Notification group label" placeholder="Group label" value={groupLabel}
      onChangeText={setGroupLabel} maxLength={160} editable={ready} autoCorrect={false}
      selectionColor={palette.accent} placeholderTextColor={palette.muted} style={fieldStyle} />
    {peers.map(peer => button('member-' + peer, 'Group member ' + peer.slice(0, 16),
      () => toggleMember(peer), !ready, members.includes(peer)))}
    {button('group-create', 'Create notification group', () => send({action: 'groupCreate', label: groupLabel, peers: members}),
      !ready || !groupLabel.trim() || !members.length)}
    <TextInput accessibilityLabel="Existing notification group code" placeholder="BFG1-…" value={groupCode}
      onChangeText={setGroupCode} maxLength={69} editable={ready} autoCapitalize="none" autoCorrect={false}
      selectionColor={palette.accent} placeholderTextColor={palette.muted} style={fieldStyle} />
    {button('group-join', 'Approve or update group members', () => send({action: 'groupJoin', label: groupLabel,
      code: groupCode.trim(), peers: members}), !ready || !groupLabel.trim() || !groupCode.trim() || !members.length)}
    {state.groups.map(group => <View key={group.topic} style={{marginVertical: 10}}>
      <Text style={textStyle}>{group.label} · {group.peers.length} approved linked members</Text>
      <Text style={{...textStyle, color: palette.muted}}>{group.peers.map(peer => peer.slice(0, 16)).join(', ') || 'No remaining linked members'}</Text>
      <View style={{flexDirection: 'row', flexWrap: 'wrap'}}>
        {button('group-code-' + group.topic, visibleGroup === group.topic ? 'Hide group code' : 'Show group code',
          () => setVisibleGroup(visibleGroup === group.topic ? '' : group.topic))}
        {button('group-edit-' + group.topic, 'Edit members for ' + group.label, () => {
          setGroupLabel(group.label); setGroupCode(group.code); setMembers(group.peers.filter(peer => peers.includes(peer)));
        })}
        {button('group-notify-' + group.topic, 'Send content update for ' + group.label,
          () => send({action: 'notify', topic: group.topic, change: 'catalog'}), !available)}
        {button('group-leave-' + group.topic, 'Leave ' + group.label,
          () => send({action: 'groupLeave', topic: group.topic}), !ready)}
      </View>
      {visibleGroup === group.topic && <Text selectable style={textStyle}>{group.code}</Text>}
    </View>)}

    {header('Import a blob')}
    <Text style={{...textStyle, color: palette.muted}}>
      Import up to 32 KiB. Choose text or a file already imported into this TV’s Bluefin storage. Larger music files use Shared music.
    </Text>
    <TextInput accessibilityLabel="Blob label" placeholder="Blob label" value={label} onChangeText={setLabel}
      maxLength={160} autoCorrect={false} selectionColor={palette.accent} placeholderTextColor={palette.muted} style={fieldStyle} />
    {links.importFile&&<><TextInput accessibilityLabel="Imported blob filename" placeholder="bluefin-import-example.bin" value={filename}
      onChangeText={setFilename} maxLength={114} autoCapitalize="none" autoCorrect={false}
      selectionColor={palette.accent} placeholderTextColor={palette.muted} style={fieldStyle} />
    {button('blob-import-file', 'Import local file', () => { void links.importFile?.(label, filename); },
      !available || !label.trim() || !filename.trim())}</>}
    <TextInput accessibilityLabel="Text to import as a blob" placeholder="Text to share" value={text}
      onChangeText={setText} maxLength={maxImportBytes} multiline autoCorrect={false}
      selectionColor={palette.accent} placeholderTextColor={palette.muted} style={fieldStyle} />
    {button('blob-import-text', 'Import text', () => { void links.importText(label, text); },
      !available || !label.trim() || !text.length)}

    {header('Share an imported blob')}
    <Text style={{...textStyle, color: palette.muted}}>Choose one directly linked recipient. Each grant lasts 10 minutes and can be revoked independently.</Text>
    {peers.map(peer => button('recipient-' + peer, 'Recipient ' + peer.slice(0, 16),
      () => setRecipient(peer), !ready, recipient === peer))}
    {state.imports.map(item => <View key={item.hash}>
      <Text style={textStyle}>{item.label} · {item.bytes} bytes</Text>
      {button('blob-share-' + item.hash, 'Share ' + item.label, () => send({action: 'share', hash: item.hash, peer: recipient}),
        !available || !recipient)}
    </View>)}
    {state.shares.filter(share => share.expires_ms > clock).map(share => <View key={share.grant} style={{marginVertical: 10}}>
      <Text style={textStyle}>{share.label} → {share.peer.slice(0, 16)} · {Math.max(1, Math.ceil((share.expires_ms - clock) / 60000))} minutes remaining</Text>
      <View style={{flexDirection: 'row', flexWrap: 'wrap'}}>
        {button('blob-code-' + share.grant, visibleGrant === share.grant ? 'Hide blob grant' : 'Show blob grant',
          () => setVisibleGrant(visibleGrant === share.grant ? '' : share.grant))}
        {button('blob-revoke-' + share.grant, 'Revoke ' + share.label,
          () => send({action: 'revoke', grant: share.grant}), !ready)}
      </View>
      {visibleGrant === share.grant && <Text selectable style={textStyle}>{share.code}</Text>}
    </View>)}

    {header('Receive a blob')}
    <Text style={{...textStyle, color: palette.muted}}>Enter a grant from a directly linked sender. Bluefin verifies the content and receives up to 4 MiB.</Text>
    <TextInput accessibilityLabel="Blob grant code" placeholder="BFB1-…" value={receiveCode} onChangeText={setReceiveCode}
      maxLength={maxBlobCode} autoCapitalize="none" autoCorrect={false} secureTextEntry
      selectionColor={palette.accent} placeholderTextColor={palette.muted} style={fieldStyle} />
    {button('blob-receive', 'Receive and verify', () => {
      const code = receiveCode.trim(); setReceiveCode(''); send({action: 'receive', code});
    }, !available || state.receiving || !receiveCode.trim())}
    {state.receiving && <>
      <Text accessibilityLiveRegion="polite" style={textStyle}>{state.received_bytes} verified bytes received</Text>
      {button('blob-cancel', 'Cancel receive', () => send({action: 'cancelReceive'}))}
    </>}
    {state.received && <>
      <Text style={textStyle}>Verified {state.received.bytes} bytes from {state.received.sender.slice(0, 16)}</Text>
      <Text selectable style={textStyle}>{state.received.hash}</Text>
      {links.saveBlob&&button('blob-save', 'Save verified blob in Bluefin storage', () => { void links.saveBlob?.(state.received!.hash); },
        saved?.hash === state.received.hash)}
      {saved?.hash === state.received.hash && <Text selectable style={textStyle}>Saved as {saved.filename}</Text>}
      {button('blob-clear', 'Clear received preview', () => send({action: 'clearReceived'}))}
    </>}
    <Text style={{...textStyle, color: palette.muted}}>
      Pausing the mesh or suspending the app retires active grants and temporary imports. Saved links and group choices remain. Revocation stops future reads; it cannot erase copies already received.
    </Text>
  </View>;
}
