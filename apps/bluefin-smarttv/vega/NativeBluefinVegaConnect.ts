import type {TurboModule} from 'react-native';
import {TurboModuleRegistry} from 'react-native';

interface Spec extends TurboModule {
  invoke(operation: string, payload: string): Promise<string>;
}

export const connectPort = {
  invoke(operation: string, payload: string): Promise<string> {
    const native = TurboModuleRegistry.get<Spec>('BluefinVegaConnect');
    if (!native) return Promise.reject(new Error('Standalone Connect is unavailable in this build.'));
    return native.invoke(operation, payload);
  },
};
