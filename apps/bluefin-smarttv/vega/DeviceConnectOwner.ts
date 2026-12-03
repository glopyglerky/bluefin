import {createDeviceLinks} from './device-connect.mjs';
import {connectPort} from './NativeBluefinVegaConnect';

// One owner for the active installation, shared by the app lifecycle and its
// Connect presentation. Route changes never create a second native identity.
export const deviceLinks = createDeviceLinks(connectPort);
