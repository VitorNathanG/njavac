public class SwitchOverLong {
    static void m(Long l) {
        switch (l) { // error: NJS1001
            default:
        }
    }
}
