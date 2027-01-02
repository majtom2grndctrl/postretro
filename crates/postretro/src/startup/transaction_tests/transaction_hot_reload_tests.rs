use postretro_foundation::transactions::{TransactionDescriptor, TransactionVocabulary};
use postretro_test_log_capture::LogCapture;

use super::*;

/// Commit a reload that leaves the mod selling what `change` makes of its list.
fn reload(shop: &mut Shop, change: impl FnOnce(&mut Vec<TransactionDescriptor>)) {
    {
        let mut data = shop.level.ctx.data_registry.borrow_mut();
        let mut vocabulary = TransactionVocabulary::clone(&data.transactions);
        change(&mut vocabulary.transactions);
        data.transactions = vocabulary.into();
    }
    shop.level.app.rebuild_reactions_after_staged_commit();
}

#[test]
fn p34_removed_transaction_warns_once_and_reordered_list_still_sells() {
    let mut shop = Shop::open("vend", false);
    shop.hold("cash", 200);
    reload(&mut shop, |sold| sold.reverse());
    shop.step_on();
    assert_eq!(shop.counts(["cash", "slugs"]), [150, 8]);

    let mut removed = None;
    reload(&mut shop, |sold| {
        let at = sold.iter().position(|sale| sale.name == "vend").unwrap();
        removed = Some(sold.remove(at));
    });
    let log = LogCapture::start();
    shop.step_on();
    shop.step_on();
    assert_eq!(shop.counts(["cash", "slugs"]), [150, 8]);
    assert_eq!(shop.count("denied"), 2);
    log.assert_logged_once(log::Level::Warn, "transaction `vend`");

    reload(&mut shop, |sold| sold.extend(removed));
    shop.step_on();
    assert_eq!(shop.counts(["cash", "slugs"]), [100, 16]);
}
