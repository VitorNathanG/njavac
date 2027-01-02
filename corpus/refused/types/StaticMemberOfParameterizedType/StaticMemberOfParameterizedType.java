import staticmember.Crate;

public class StaticMemberOfParameterizedType {
    Crate.Lid<String> lid;
    Crate<String>.Lid<String> selected; // error: NJS0001
}
