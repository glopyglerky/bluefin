import accountClient from './account-client.cjs';
import {connectPort} from './NativeBluefinVegaConnect';

// App-owned, independent of the Connect presentation and standalone peer owner.
export const account = accountClient.create(accountClient.nativePort(connectPort));
