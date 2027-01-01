//! Signs in to a server through the browser, and lists the libraries of the account:
//! `cargo run -p dronerefly-library-remote --example sign_in -- http://127.0.0.1:8080/api`

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), dronerefly_library::LibraryError> {
    use dronerefly_library_remote::Remote;

    let address = std::env::args().nth(1);
    let address = address.unwrap_or("http://127.0.0.1:8080/api".into());
    pollster::block_on(async {
        let signing_in = Remote::new(&address, None)?
            .sign_in("Example", None)
            .await?;
        println!("Open this page in the browser:\n{}", signing_in.page());
        let remote = signing_in.wait(|| true).await?;
        let offered = remote.libraries().await?;
        println!("Signed in as {}", offered.account.unwrap_or_default());
        for one in offered.libraries {
            println!("{}: {:?} flights", one.info.name, one.info.count);
        }
        remote.sign_out().await
    })
}

/// A page signs in with a redirection of its own
#[cfg(target_arch = "wasm32")]
fn main() {}
