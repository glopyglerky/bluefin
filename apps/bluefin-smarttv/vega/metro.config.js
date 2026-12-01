const path = require('node:path');
const {getDefaultConfig, mergeConfig} = require('@react-native/metro-config');

const defaults = getDefaultConfig(__dirname);
module.exports = mergeConfig(defaults, {
  watchFolders: [...(defaults.watchFolders ?? []), path.resolve(__dirname, '../../bluefin-universal')],
});
