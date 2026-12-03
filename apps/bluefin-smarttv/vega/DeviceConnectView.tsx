import React, {useEffect, useState} from 'react';
import {AppState, Image, Pressable, ScrollView, Text, TextInput, useWindowDimensions, View} from 'react-native';
import {codeWindows, maxAudioCode, maxDeviceCode} from './device-connect.mjs';
import {deviceLinks as links} from './DeviceConnectOwner';
import {MeshProtocolsView} from './MeshProtocolsView';

export const connectMark = {
  light: require('./assets/image/bluefin-light.png'),
  dark: require('./assets/image/bluefin-dark.png'),
};

type Palette = {background: string; panel: string; hover: string; text: string; muted: string; accent: string; line: string};
type AudioOutput = {id: string; title: string; url: string};
type Props = {
  appearance: 'light' | 'dark';
  palette: Palette;
  onBack: () => void;
  onAccount: () => void;
  connected: boolean;
  onPlayAudio: (output: AudioOutput, onEnded: () => void) => Promise<void>;
  onStopAudio: (id: string) => void;
  onPauseAudio: (id: string, paused: boolean) => Promise<void>;
};

export function DeviceConnectView({appearance, palette, onBack, onAccount, connected, onPlayAudio, onStopAudio, onPauseAudio}: Props) {
  const [state, setState] = useState(links.snapshot());
  const [focused, setFocused] = useState('');
  const [typed, setTyped] = useState('');
  const [codeWindow, setCodeWindow] = useState(1800);
  const [showText, setShowText] = useState(false);
  const [audioCode, setAudioCode] = useState('');
  const [filename, setFilename] = useState('');
  const [visibleOffer, setVisibleOffer] = useState('');
  const [playbackMessage, setPlaybackMessage] = useState('');
  const [playing, setPlaying] = useState(false);
  const [paused, setPaused] = useState(false);
  const [clock, setClock] = useState(Date.now());
  const {height, width} = useWindowDimensions();
  const canIssue = state.ready && !state.busy && !state.issuer && !state.claim;
  const imageSide = Math.max(120, Math.min(380, height * 0.48, width - 70));

  useEffect(() => {
    const unsubscribe = links.subscribe(setState);
    return () => { unsubscribe(); void links.hide(); };
  }, []);

  useEffect(() => {
    if (AppState.currentState === 'active') void links.activate(appearance);
    const listener = AppState.addEventListener('change', next => {
      if (next !== 'active') {
        setShowText(false);
        setTyped('');
        setAudioCode('');
        setVisibleOffer('');
      }
    });
    return () => listener.remove();
  }, [appearance]);

  useEffect(() => {
    const id = setInterval(() => {
      setClock(Date.now());
    }, 1200);
    return () => clearInterval(id);
  }, []);

  const current = state.invitation && state.invitation.expires > clock ? state.invitation : null;
  useEffect(() => { setShowText(false); }, [current?.code]);

  const output = state.audioOutput;
  useEffect(() => {
    setPlaying(false);
    setPaused(false);
    if (!output) return;
    let present = true;
    const finished = () => { void links.stopAudio(); };
    setPlaybackMessage('');
    void onPlayAudio(output, finished).then(() => { if (present) setPlaying(true); }).catch(() => {
      if (present) {
        setPlaybackMessage('The TV player could not play this shared file.');
        finished();
      }
    });
    return () => { present = false; onStopAudio(output.id); };
  }, [output?.id]);

  function button(label: string, action: () => unknown, disabled = false) {
    return <Pressable accessibilityRole="button" key={label} focusable disabled={disabled}
      accessibilityState={{disabled}} onPress={action}
      onFocus={() => setFocused(label)} onBlur={() => setFocused(value => value === label ? '' : value)}
      style={{borderWidth: 3, borderColor: focused === label ? palette.accent : palette.line,
        borderRadius: 10, backgroundColor: focused === label ? palette.hover : palette.panel,
        opacity: disabled ? 0.55 : 1, margin: 5, paddingHorizontal: 18, paddingVertical: 12}}>
      <Text style={{fontSize: 20, color: palette.text}}>{label}</Text>
    </Pressable>;
  }

  return <ScrollView style={{flex: 1, backgroundColor: palette.background}}
    contentContainerStyle={{padding: 14, paddingBottom: 44}} keyboardShouldPersistTaps="handled">
    <View style={{flexDirection: 'row', flexWrap: 'wrap'}}>
      {button('Back to Bluefin', onBack)}
      {button(connected ? 'Media-server account settings' : 'Connect a media server', onAccount)}
    </View>
    <Text accessibilityRole="header" style={{color: palette.text, fontSize: 32, marginVertical: 14}}>Bluefin Connect</Text>
    <Text style={{color: palette.muted, fontSize: 19}}>
      Link another Bluefin installation directly. Your media-server account stays separate.
    </Text>

    <View style={{alignItems: 'center', marginVertical: 16}}>
      {current ? <>
        <Image source={{uri: 'data:image/png;base64,' + current.png}} resizeMode="contain"
          style={{width: imageSide, height: imageSide}}
          accessible accessibilityLabel="One-use Bluefin connection QR code" />
        <Text style={{color: palette.text, fontSize: 20}}>Scan with Bluefin Connect on the other device.</Text>
        {button(showText ? 'Hide connection code' : 'Show connection code', () => setShowText(!showText))}
        {showText && <Text selectable style={{color: palette.text, fontSize: 16, padding: 10}}>{current.code}</Text>}
      </> : <>
      <Pressable accessibilityRole="button" accessibilityLabel="Create a one-use device code" focusable
        accessibilityState={{disabled: !canIssue}}
        hasTVPreferredFocus={canIssue}
        disabled={!canIssue} onPress={() => { void links.issue(codeWindow); }}
        onFocus={() => setFocused('fin')} onBlur={() => setFocused(value => value === 'fin' ? '' : value)}
        style={{padding: 18, borderWidth: 3, borderRadius: 14, alignItems: 'center',
          borderColor: focused === 'fin' ? palette.accent : palette.line}}>
        <Image source={connectMark[appearance]} resizeMode="contain" style={{width: imageSide * 0.5, height: imageSide * 0.5}} />
        <Text style={{color: palette.text, marginTop: 12, fontSize: 20}}>Create a one-use code</Text>
      </Pressable>
      {canIssue && <View style={{alignItems: 'center'}}>
        <Text style={{color: palette.text, fontSize: 18}}>Code expires after</Text>
        <View style={{flexDirection: 'row', flexWrap: 'wrap'}}>
          {codeWindows.map(({seconds, label}) => <Pressable key={seconds} accessibilityRole="radio"
            accessibilityState={{checked: codeWindow === seconds}} focusable onPress={() => setCodeWindow(seconds)}
            onFocus={() => setFocused(label)} onBlur={() => setFocused(value => value === label ? '' : value)}
            style={{padding: 12, borderWidth: 2, borderColor: focused === label ? palette.accent : palette.line}}>
            <Text style={{color: palette.text, fontWeight: codeWindow === seconds ? 'bold' : 'normal'}}>{label}</Text>
          </Pressable>)}
        </View>
      </View>}
      </>}
      {state.issuer && button('Retire this code', () => { void links.cancel(); }, state.busy)}
    </View>

    <Text accessibilityLiveRegion="polite" style={{color: palette.text, marginVertical: 8, fontSize: 19}}>
      {state.message || (state.busy ? 'Working on this device link…' : '')}
    </Text>
    {!state.ready && !state.busy && button('Retry protected storage', () => { void links.activate(appearance); })}
    <Text accessibilityRole="header" style={{color: palette.text, fontSize: 24, marginTop: 12}}>Enter a device code</Text>
    {state.claim ? <View style={{flexDirection: 'row', flexWrap: 'wrap'}}>
      {button('Resume saved request', () => { void links.resume(); }, state.busy)}
      {state.claim.phase !== 'acknowledge' && state.claim.expires <= clock
        && button('Discard expired request', () => { void links.discardExpired(); }, state.busy)}
    </View> : <>
      <TextInput accessibilityLabel="Bluefin device connection code" value={typed}
        onChangeText={setTyped} maxLength={maxDeviceCode} autoCapitalize="none"
        autoCorrect={false} secureTextEntry selectionColor={palette.accent} placeholderTextColor={palette.muted}
        editable={state.ready && !state.busy && !state.issuer}
        style={{color: palette.text, borderColor: palette.line, borderWidth: 2, minHeight: 52, marginVertical: 8, padding: 12}} />
      {button('Link device', () => {
        const code = typed;
        setTyped('');
        setAudioCode('');
        setVisibleOffer('');
        void links.receive(code);
      }, !state.ready || state.busy || state.issuer || !typed.trim())}
    </>}

    <Text accessibilityRole="header" style={{color: palette.text, fontSize: 24, marginTop: 16}}>Linked devices</Text>
    {!state.peers.length && <Text style={{color: palette.muted, fontSize: 19}}>No devices linked yet.</Text>}
    {state.peers.map(id => <View key={id} style={{marginVertical: 7}}>
      <Text accessibilityLabel={'Device fingerprint ' + id} style={{color: palette.text, fontSize: 18}}>{id}</Text>
      {button('Remove device ' + id.slice(0, 8), () => { void links.forget(id); },
        state.busy || state.issuer || Boolean(state.claim))}
    </View>)}
    <MeshProtocolsView state={state.protocols} peers={state.peers} saved={state.savedBlob ?? null}
      ready={state.ready} palette={palette} clock={clock} />
    {state.peers.length > 0 && <>
      <Text accessibilityRole="header" style={{color: palette.text, fontSize: 24, marginTop: 16}}>Shared music</Text>
      <TextInput accessibilityLabel="Shared song code" placeholder="Shared song code" value={audioCode}
        onChangeText={setAudioCode} maxLength={maxAudioCode} autoCapitalize="none" autoCorrect={false}
        secureTextEntry selectionColor={palette.accent} placeholderTextColor={palette.muted}
        style={{color: palette.text, borderColor: palette.line, borderWidth: 2, minHeight: 52, marginVertical: 8, padding: 12}} />
      {button('Preview shared song', () => {
        const code = audioCode;
        setAudioCode('');
        setPlaybackMessage('');
        void links.previewAudio(code);
      }, !state.ready || state.busy || Boolean(output) || !audioCode.trim())}
      {state.receivedAudio && <Text style={{color: palette.text, fontSize: 20}}>{state.receivedAudio.title}</Text>}
      {state.receivedAudio && !output && button('Play shared song', () => { void links.playAudio(); },
        state.busy)}
      {output && <View style={{flexDirection: 'row', flexWrap: 'wrap'}}>
        {playing && button(paused ? 'Resume shared song' : 'Pause shared song', () => {
          const next = !paused;
          void onPauseAudio(output.id, next).then(() => setPaused(next)).catch(() => {
            setPlaybackMessage('The TV player could not resume this song.');
          });
        })}
        {button('Stop shared song', () => { onStopAudio(output.id); void links.stopAudio(); })}
      </View>}
      {!!playbackMessage && <Text accessibilityLiveRegion="polite" style={{color: palette.text}}>{playbackMessage}</Text>}

      <Text accessibilityRole="header" style={{color: palette.text, fontSize: 24, marginTop: 16}}>Share imported music</Text>
      <Text style={{color: palette.muted, fontSize: 19}}>Enter the filename of a PCM WAV imported into this TV’s Bluefin storage.</Text>
      <TextInput accessibilityLabel="Imported WAV filename" placeholder="bluefin-import-song.wav" value={filename}
        onChangeText={setFilename} maxLength={99} autoCapitalize="none" autoCorrect={false}
        selectionColor={palette.accent} placeholderTextColor={palette.muted}
        style={{color: palette.text, borderColor: palette.line, borderWidth: 2, minHeight: 52, marginVertical: 8, padding: 12}} />
      {(state.sharedAudio ?? []).filter(song => song.expires > clock).map(song => <View key={song.id}>
        <Text style={{color: palette.text, fontSize: 20}}>{song.title} → {song.recipient.slice(0, 8)}</Text>
        {button(visibleOffer === song.id ? 'Hide song code' : 'Show song code',
          () => setVisibleOffer(visibleOffer === song.id ? '' : song.id))}
        {visibleOffer === song.id && <Text selectable style={{color: palette.text}}>{song.code}</Text>}
        {button('Stop sharing this song', () => { void links.revokeAudio(song.id); }, state.busy)}
      </View>)}
      {state.peers.map(id => button('Share with ' + id.slice(0, 8),
        () => { setVisibleOffer(''); void links.shareAudio(id, filename); },
        !state.ready || state.busy || !filename.trim()))}
    </>}
    <Text style={{color: palette.muted, fontSize: 17, marginTop: 12}}>A link by itself does not grant access to either device’s library.</Text>
  </ScrollView>;
}
