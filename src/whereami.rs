//! Где сейчас этот компьютер: спрашиваем Windows, когда человек сам хочет отправить своё место.

use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator, PositionAccuracy};

use crate::lang::tr;

/// Ждёт ответа Windows, поэтому вызывать не из потока окна.
pub fn find() -> Result<(f64, f64), String> {
    if crate::desktop::demo() {
        return Ok((44.8176, 20.4569));
    }
    let failed = |_| tr("Windows не смогла определить место", "Windows could not find your location").to_string();
    let access = Geolocator::RequestAccessAsync().and_then(|a| a.join()).map_err(failed)?;
    if access == GeolocationAccessStatus::Denied {
        return Err(tr(
            "Определение места выключено: Параметры Windows → Конфиденциальность → Расположение",
            "Location is turned off: Windows Settings → Privacy → Location",
        )
        .into());
    }
    let read = || -> windows::core::Result<(f64, f64)> {
        let locator = Geolocator::new()?;
        locator.SetDesiredAccuracy(PositionAccuracy::High)?;
        let at = locator.GetGeopositionAsync()?.join()?.Coordinate()?.Point()?.Position()?;
        Ok((at.Latitude, at.Longitude))
    };
    read().map_err(failed)
}
