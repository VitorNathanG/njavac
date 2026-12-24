public class CloneUnhandled {
    Object copy() {
        return super.clone(); // error: NJS0001
    }
}
