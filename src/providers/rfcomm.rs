use std::mem::{size_of, zeroed};
use std::ptr::{from_ref, null_mut};
use windows_sys::Win32::Devices::Bluetooth::{AF_BTH, BTHPROTO_RFCOMM, SOCKADDR_BTH};
use windows_sys::Win32::Networking::WinSock::{
    FD_SET, FIONBIO, INVALID_SOCKET, SO_ERROR, SOCK_STREAM, SOCKET, SOL_SOCKET, TIMEVAL,
    WSACleanup, WSADATA, WSAEWOULDBLOCK, WSAGetLastError, WSAStartup, closesocket, connect,
    getsockopt, ioctlsocket, recv, select, send, socket,
};
use windows_sys::core::GUID;

use std::time::Instant;
pub(super) struct Winsock;

impl Winsock {
    pub(super) fn start() -> Option<Self> {
        let mut data: WSADATA = unsafe { zeroed() };
        if unsafe { WSAStartup(0x0202, &mut data) } == 0 {
            Some(Self)
        } else {
            None
        }
    }

    pub(super) fn connect(&self, address: u64, service: GUID, limit: Instant) -> Option<Socket> {
        Socket::connect(address, service, limit)
    }
}

impl Drop for Winsock {
    fn drop(&mut self) {
        unsafe { WSACleanup() };
    }
}

pub(super) struct Socket(SOCKET);
impl Drop for Socket {
    fn drop(&mut self) {
        unsafe { closesocket(self.0) };
    }
}

impl Socket {
    fn wait(&self, writable: bool, deadline: Instant) -> bool {
        loop {
            if crate::hid_util::poll_stopped() {
                return false;
            }
            let us = deadline
                .saturating_duration_since(Instant::now())
                .as_micros();
            if us == 0 {
                return false;
            }
            let slice_us = us.min(100_000);
            let timeout = TIMEVAL {
                tv_sec: (slice_us / 1_000_000) as i32,
                tv_usec: (slice_us % 1_000_000) as i32,
            };
            let mut set: FD_SET = unsafe { zeroed() };
            set.fd_count = 1;
            set.fd_array[0] = self.0;
            let mut except_set: FD_SET = unsafe { zeroed() };
            except_set.fd_count = 1;
            except_set.fd_array[0] = self.0;
            let (read, write, except) = if writable {
                (null_mut(), &raw mut set, &raw mut except_set)
            } else {
                (&raw mut set, null_mut(), null_mut())
            };
            let rc = unsafe { select(0, read, write, except, &timeout) };
            if rc > 0 {
                if writable && except_set.fd_count > 0 {
                    return false;
                }
                return true;
            }
            if rc < 0 {
                return false;
            }
        }
    }

    fn connect(addr: u64, service: GUID, limit: Instant) -> Option<Self> {
        if limit <= Instant::now() {
            return None;
        }
        let raw = unsafe { socket(i32::from(AF_BTH), SOCK_STREAM, BTHPROTO_RFCOMM as i32) };
        if raw == INVALID_SOCKET {
            return None;
        }
        let socket = Socket(raw);
        let mut nonblocking = 1;
        if unsafe { ioctlsocket(raw, FIONBIO, &mut nonblocking) } != 0 {
            return None;
        }
        let target = SOCKADDR_BTH {
            addressFamily: AF_BTH,
            btAddr: addr,
            serviceClassId: service,
            port: 0,
        };
        if unsafe {
            connect(
                raw,
                from_ref(&target).cast(),
                size_of::<SOCKADDR_BTH>() as i32,
            )
        } != 0
        {
            if unsafe { WSAGetLastError() } != WSAEWOULDBLOCK || !socket.wait(true, limit) {
                return None;
            }
            let mut error = 0i32;
            let mut len = size_of::<i32>() as i32;
            if unsafe { getsockopt(raw, SOL_SOCKET, SO_ERROR, (&raw mut error).cast(), &mut len) }
                != 0
                || error != 0
            {
                return None;
            }
        }
        Some(socket)
    }

    pub(super) fn receive(&self, buffer: &mut [u8], deadline: Instant) -> Option<usize> {
        if !self.wait(false, deadline) {
            return None;
        }
        let size = unsafe { recv(self.0, buffer.as_mut_ptr(), buffer.len() as i32, 0) };
        (size > 0).then_some(size as usize)
    }

    pub(super) fn send_all(&self, mut bytes: &[u8], deadline: Instant) -> bool {
        while !bytes.is_empty() {
            if !self.wait(true, deadline) {
                return false;
            }
            let sent = unsafe { send(self.0, bytes.as_ptr(), bytes.len() as i32, 0) };
            if sent <= 0 {
                return false;
            }
            bytes = &bytes[sent as usize..];
        }
        true
    }
}
