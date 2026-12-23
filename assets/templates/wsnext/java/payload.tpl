<%!
{{globalCode}}
%><%
try {
{{requestChannel}}
{{requestDecryptionChain}}
{{runtimeBootstrap}}
{{responseEncryptionChain}}
{{responseChannel}}
} catch (Throwable e) {
}
%>