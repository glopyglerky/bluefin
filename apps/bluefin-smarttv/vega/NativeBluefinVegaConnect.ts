import type {TurboModule} from 'react-native';
import {TurboModuleRegistry} from 'react-native';
import queue from './native-port-queue.cjs';

interface Spec extends TurboModule {
  invoke(operation: string, payload: string): Promise<string>;
}

export const connectPort: {invoke(operation:string,payload:string):Promise<string>} =
  queue.create(() => TurboModuleRegistry.get<Spec>('BluefinVegaConnect'));
