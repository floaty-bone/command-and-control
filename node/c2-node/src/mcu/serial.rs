//! The serial port a flight controller board is wired to: on a Nucleo, the ST-LINK's virtual COM port, on the same
//! USB cable that flashes it.

use tokio_serial::SerialPortBuilderExt;

use super::link::Halves;

pub fn open(port: &str, baud: u32) -> std::io::Result<Halves> {
    let stream = tokio_serial::new(port, baud)
        .open_native_async()
        .map_err(std::io::Error::other)?;
    let (rd, wr) = tokio::io::split(stream);
    Ok((Box::new(rd), Box::new(wr)))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn a_port_that_isnt_there_is_an_error() {
        let port = if cfg!(windows) {
            "COM250"
        } else {
            "/dev/ttyC2-none"
        };
        assert!(super::open(port, 921_600).is_err());
    }
}
